use super::*;

use crate::ClientCore;
use bytes::BytesMut;
use futures_util::StreamExt;
use protocol_wire::{
    EventBody, EventEnvelope, SnapshotReason, SnapshotRequest, WorkspaceConnectRequest,
    WorkspaceListRequest,
};
use tokio::time::timeout;

struct Restored {
    client: QuicClient,
    workspace: WorkspaceId,
    session_id: SessionId,
    /// 再接続後の一括復帰を購読者へ知らせる event。
    recovery: Option<EventEnvelope>,
}

enum RequestOutcome {
    Body(Result<ResponseBody, ConnectionError>),
    /// 送信せずに失敗させ、接続は維持する。
    Failed(ConnectionError),
    Cancelled,
}

/// 再接続待ちの期限と試行回数。
///
/// 期限は切断時に一度だけ決めて保持する。command の処理で反復しても待ち時間を
/// 数え直さない。更新するのは復元の成功と失敗だけ。
#[derive(Default)]
pub(super) struct ReconnectBackoff {
    attempts: u32,
    deadline: Option<tokio::time::Instant>,
}

impl ReconnectBackoff {
    /// 待つべき期限。まだ無ければここで決める。
    pub(super) fn deadline(&mut self) -> tokio::time::Instant {
        *self.deadline.get_or_insert_with(|| {
            tokio::time::Instant::now() + quic::reconnect_delay(self.attempts)
        })
    }

    /// 復元の待機中か。待機中は要求ごとに接続を試みない。
    pub(super) fn waiting(&self) -> bool {
        self.deadline.is_some()
    }

    pub(super) fn succeeded(&mut self) {
        self.attempts = 0;
        self.deadline = None;
    }

    pub(super) fn failed(&mut self) {
        self.attempts = self.attempts.saturating_add(1);
        self.deadline = None;
    }

    /// 再試行を止める（認証拒否・明示的な切断）。
    pub(super) fn suspend(&mut self) {
        self.deadline = None;
    }
}

pub(super) async fn run(
    mut config: QuicConnectionConfig,
    mut commands: tokio::sync::mpsc::Receiver<Command>,
    started: mpsc::SyncSender<Result<WorkspaceId, ConnectionError>>,
    session: Arc<Mutex<Option<SessionId>>>,
) {
    let mut core = ClientCore::default();
    let mut subscribers: Vec<mpsc::SyncSender<EventEnvelope>> = Vec::new();
    let first = match restore(&config, &mut core, &mut subscribers).await {
        Ok(restored) => restored,
        Err(error) => {
            let _ = started.send(Err(error));
            return;
        }
    };
    if let Ok(mut current) = session.lock() {
        *current = Some(first.session_id.clone());
    }
    // 一度解決した Workspace を再接続でも使い、接続中に選択先を変えない。
    config.workspace_id = Some(first.workspace.clone());
    if started.send(Ok(first.workspace.clone())).is_err() {
        first.client.shutdown().await;
        return;
    }
    let mut socket = Some(first.client);
    let mut paused = false;
    let mut backoff = ReconnectBackoff::default();

    loop {
        enum Wait {
            Command(Option<Command>),
            Reconnect,
        }

        let wait = if let Some(client) = socket.as_mut() {
            let (control, bulk) = client.readers();
            tokio::select! {
                command = commands.recv() => Wait::Command(command),
                message = control.next() => {
                    if apply_frame(message, &mut core, &mut subscribers) {
                        continue;
                    }
                    fail_connection(&mut socket, &mut core, &session);
                    continue;
                }
                message = bulk.next() => {
                    if apply_frame(message, &mut core, &mut subscribers) {
                        continue;
                    }
                    fail_connection(&mut socket, &mut core, &session);
                    continue;
                }
            }
        } else if paused {
            Wait::Command(commands.recv().await)
        } else {
            // 再接続の期限は切断時に一度だけ決めて保持する。command を処理しても
            // 数え直さない。数え直すと購読要求が続く限り再接続されない。
            let at = backoff.deadline();
            tokio::select! {
                _ = tokio::time::sleep_until(at) => Wait::Reconnect,
                command = commands.recv() => Wait::Command(command),
            }
        };

        match wait {
            Wait::Reconnect => match restore(&config, &mut core, &mut subscribers).await {
                Ok(restored) => {
                    set_session(&session, &restored.session_id);
                    publish_recovery(&mut subscribers, restored.recovery);
                    socket = Some(restored.client);
                    backoff.succeeded();
                }
                Err(ConnectionError::Rejected(_)) => {
                    // 認証拒否は一時切断ではない。購読者を切断し、再試行しない。
                    clear_session(&session);
                    subscribers.clear();
                    paused = true;
                    backoff.suspend();
                }
                Err(_) => {
                    clear_session(&session);
                    backoff.failed();
                }
            },
            Wait::Command(None) => break,
            Wait::Command(Some(command)) => {
                paused = false;
                match command {
                    Command::Disconnect(reply) => {
                        close(&mut socket).await;
                        core.disconnect();
                        clear_session(&session);
                        paused = true;
                        backoff.suspend();
                        let _ = reply.send(());
                    }
                    Command::Subscribe(reply) => {
                        let (sender, receiver) = mpsc::sync_channel(256);
                        subscribers.push(sender);
                        let _ = reply.send(receiver);
                    }
                    Command::Request(body, deadline, reply) => {
                        // まだ送信していない操作は、待ち手が破棄された後に実行しない。
                        if reply.is_cancelled() {
                            continue;
                        }
                        if std::time::Instant::now() >= deadline {
                            reply.send(Err(ConnectionError::Unavailable));
                            continue;
                        }
                        let result = tokio::time::timeout_at(
                            tokio::time::Instant::from_std(deadline),
                            async {
                                if socket.is_none() {
                                    // 再接続待ちの間は要求ごとに接続を試みない。再試行は
                                    // バックグラウンドの復元だけが担う。
                                    if backoff.waiting() {
                                        return RequestOutcome::Failed(
                                            ConnectionError::Unavailable,
                                        );
                                    }
                                    let restored =
                                        match restore(&config, &mut core, &mut subscribers).await {
                                            Ok(restored) => restored,
                                            Err(error) => {
                                                // 要求経由の失敗もバックオフへ反映する。
                                                backoff.failed();
                                                return RequestOutcome::Body(Err(error));
                                            }
                                        };
                                    set_session(&session, &restored.session_id);
                                    publish_recovery(&mut subscribers, restored.recovery);
                                    socket = Some(restored.client);
                                    backoff.succeeded();
                                }
                                // 復元を待つ間に待ち手が消えた要求は送信しない。
                                if reply.is_cancelled() {
                                    return RequestOutcome::Cancelled;
                                }
                                // 復元を待つ間に期限を過ぎた要求は送らない。Host は実行して
                                // いないため、送信失敗と違って接続も切らない。
                                if std::time::Instant::now() >= deadline {
                                    return RequestOutcome::Failed(ConnectionError::Unavailable);
                                }
                                let body = if let Some(client) = socket.as_mut() {
                                    exchange(client, body, &mut core, &mut subscribers).await
                                } else {
                                    Err(ConnectionError::Unavailable)
                                };
                                RequestOutcome::Body(body)
                            },
                        )
                        .await
                        .unwrap_or(RequestOutcome::Body(Err(ConnectionError::Unavailable)));
                        let result = match result {
                            RequestOutcome::Cancelled => continue,
                            RequestOutcome::Failed(error) => {
                                // 送信していない要求の失敗では接続を閉じない。
                                reply.send(Err(error));
                                continue;
                            }
                            RequestOutcome::Body(result) => result,
                        };
                        if let Err(error) = &result {
                            close(&mut socket).await;
                            core.disconnect();
                            clear_session(&session);
                            if matches!(error, ConnectionError::Rejected(_)) {
                                subscribers.clear();
                                paused = true;
                                backoff.suspend();
                            }
                        }
                        reply.send(result);
                    }
                }
            }
        }
    }
    close(&mut socket).await;
    clear_session(&session);
}

fn set_session(session: &Arc<Mutex<Option<SessionId>>>, session_id: &SessionId) {
    if let Ok(mut current) = session.lock() {
        *current = Some(session_id.clone());
    }
}

fn clear_session(session: &Arc<Mutex<Option<SessionId>>>) {
    if let Ok(mut current) = session.lock() {
        *current = None;
    }
}

fn fail_connection(
    socket: &mut Option<QuicClient>,
    core: &mut ClientCore,
    session: &Arc<Mutex<Option<SessionId>>>,
) {
    if let Some(client) = socket.take() {
        // 送信失敗後の stream を再利用しない。close packet は次回接続で置き換わる。
        drop(client);
    }
    core.disconnect();
    clear_session(session);
}

fn apply_frame(
    message: Option<Result<BytesMut, std::io::Error>>,
    core: &mut ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> bool {
    let Some(Ok(bytes)) = message else {
        return false;
    };
    let Ok(message) = serde_json::from_slice::<ServerMessage>(&bytes) else {
        return false;
    };
    match core.receive(message) {
        Ok(Some(event)) => {
            publish(subscribers, event);
            true
        }
        Ok(None) => true,
        Err(_) => false,
    }
}

async fn close(socket: &mut Option<QuicClient>) {
    if let Some(client) = socket.take() {
        client.shutdown().await;
    }
}

async fn restore(
    config: &QuicConnectionConfig,
    core: &mut ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> Result<Restored, ConnectionError> {
    timeout(
        Duration::from_secs(30),
        restore_inner(config, core, subscribers),
    )
    .await
    .unwrap_or(Err(ConnectionError::Unavailable))
}

async fn restore_inner(
    config: &QuicConnectionConfig,
    core: &mut ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> Result<Restored, ConnectionError> {
    let (mut client, hello) = config.authenticate().await?;
    let session_id = hello.session_id.clone();
    core.connected()?;
    // Host の認証応答を優先し、指定も応答も無い場合だけ一覧の先頭を使う。
    let workspace = match hello
        .workspace_id
        .clone()
        .or_else(|| config.workspace_id.clone())
    {
        Some(workspace) => workspace,
        None => {
            let list = exchange(
                &mut client,
                RequestBody::WorkspaceList(WorkspaceListRequest::default()),
                core,
                subscribers,
            )
            .await?;
            match list {
                ResponseBody::WorkspaceList(list) => list
                    .workspaces
                    .first()
                    .map(|workspace| workspace.workspace_id.clone())
                    .ok_or_else(|| {
                        ConnectionError::Connection(
                            "HostにWorkspaceが登録されていません".to_owned(),
                        )
                    })?,
                _ => {
                    return Err(ConnectionError::Connection(
                        "Workspace一覧を取得できません".to_owned(),
                    ));
                }
            }
        }
    };
    let connected = exchange(
        &mut client,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: workspace.clone(),
        }),
        core,
        subscribers,
    )
    .await?;
    if !matches!(connected, ResponseBody::WorkspaceConnect(_)) {
        return Err(ConnectionError::Connection(
            "Workspace接続が拒否されました".to_owned(),
        ));
    }
    // 再接続時は資源への attachment を復元する。更新要求の再送はしない。
    let snapshot = exchange(
        &mut client,
        RequestBody::SnapshotResync(SnapshotRequest {
            workspace_id: workspace.clone(),
            reason: SnapshotReason::Reconnect,
        }),
        core,
        subscribers,
    )
    .await?;
    let recovery = match snapshot {
        ResponseBody::SnapshotResync(response) => Some(EventEnvelope {
            event_sequence: response.snapshot.event_watermark,
            body: EventBody::SnapshotRequired {
                workspace_id: workspace.clone(),
                reason: SnapshotReason::Reconnect,
            },
        }),
        _ => {
            return Err(ConnectionError::Connection(
                "snapshot取得が拒否されました".to_owned(),
            ));
        }
    };
    Ok(Restored {
        client,
        workspace,
        session_id,
        recovery,
    })
}

fn publish_recovery(
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
    recovery: Option<EventEnvelope>,
) {
    if let Some(event) = recovery {
        publish(subscribers, event);
    }
}

fn publish(subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>, event: EventEnvelope) {
    // 欠落時は receiver を切断し、既存の snapshot 復旧へ移行させる。
    subscribers.retain(|sender| sender.try_send(event.clone()).is_ok());
}

async fn exchange(
    client: &mut QuicClient,
    body: RequestBody,
    core: &mut ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> Result<ResponseBody, ConnectionError> {
    let (request, mut reply) = core.begin(body)?;
    let result = timeout(Duration::from_secs(35), async {
        client
            .send(&request)
            .await
            .map_err(|error| ConnectionError::Connection(error.to_string()))?;
        loop {
            let (control, bulk) = client.readers();
            let message = tokio::select! {
                message = control.next() => message,
                message = bulk.next() => message,
            };
            let Some(Ok(bytes)) = message else {
                return Err(ConnectionError::Connection(
                    "Host接続が終了しました".to_owned(),
                ));
            };
            let message = serde_json::from_slice::<ServerMessage>(&bytes)
                .map_err(|_| ConnectionError::Connection("Host応答の形式が不正です".to_owned()))?;
            if let Some(event) = core.receive(message)? {
                publish(subscribers, event);
            }
            match reply.try_recv() {
                Ok(Some(Ok(body))) => {
                    return Ok(body);
                }
                Ok(None) => {}
                _ => return Err(ConnectionError::Unavailable),
            }
        }
    })
    .await;
    result.unwrap_or(Err(ConnectionError::Unavailable))
}

impl From<crate::ClientError> for ConnectionError {
    fn from(error: crate::ClientError) -> Self {
        match error {
            crate::ClientError::Disconnected => ConnectionError::Unavailable,
            other => ConnectionError::Connection(other.to_string()),
        }
    }
}
