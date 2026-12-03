use super::*;

pub(super) async fn run(
    mut config: QuicConnectionConfig,
    mut commands: tokio::sync::mpsc::Receiver<Command>,
    started: mpsc::SyncSender<Result<WorkspaceId, BackendServiceError>>,
    session: Arc<Mutex<Option<SessionId>>>,
) {
    let mut core = client_core::ClientCore::default();
    let mut subscribers = Vec::new();
    let (mut socket, workspace, session_id) =
        match restore(&config, &mut core, &mut subscribers).await {
            Ok((client, workspace, session_id)) => (Some(client), workspace, session_id),
            Err(error) => {
                let _ = started.send(Err(error));
                return;
            }
        };
    if let Ok(mut current) = session.lock() {
        *current = Some(session_id);
    }
    // 一度解決した Workspace を再接続でも使い、接続中に選択先を変えない。
    config.workspace_id = Some(workspace.clone());
    if started.send(Ok(workspace)).is_err() {
        close(&mut socket).await;
        return;
    }
    loop {
        let command = if let Some(client) = socket.as_mut() {
            tokio::select! {
                command = commands.recv() => command,
                message = client.recv() => {
                    match message {
                        Ok(message) => match core.receive(message) {
                            Ok(Some(event)) => publish(&mut subscribers, event),
                            Ok(None) => {},
                            Err(_) => { socket = None; subscribers.clear(); }
                        },
                        _ => { core.disconnect(); socket = None; subscribers.clear(); }
                    }
                    continue;
                }
            }
        } else {
            commands.recv().await
        };
        let Some(command) = command else { break };
        match command {
            Command::Disconnect(reply) => {
                close(&mut socket).await;
                core.disconnect();
                subscribers.clear();
                let _ = reply.send(());
            }
            Command::Subscribe(reply) => {
                let (sender, receiver) = mpsc::sync_channel(256);
                subscribers.push(sender);
                let _ = reply.send(BackendEventReceiver::from_receiver(receiver));
            }
            Command::Request(body, deadline, reply) => {
                // まだ送信していない操作は、待ち手が破棄された後に実行しない。
                if reply.is_cancelled() {
                    continue;
                }
                if std::time::Instant::now() >= deadline {
                    reply.send(Err(BackendServiceError::Unavailable));
                    continue;
                }
                let result =
                    tokio::time::timeout_at(tokio::time::Instant::from_std(deadline), async {
                        if socket.is_none() {
                            let (client, _, session_id) =
                                restore(&config, &mut core, &mut subscribers).await?;
                            if let Ok(mut current) = session.lock() {
                                *current = Some(session_id);
                            }
                            socket = Some(client);
                        }
                        if let Some(client) = socket.as_mut() {
                            exchange(client, body, &mut core, &mut subscribers).await
                        } else {
                            Err(BackendServiceError::Unavailable)
                        }
                    })
                    .await
                    .unwrap_or(Err(BackendServiceError::Unavailable));
                if result.is_err() {
                    close(&mut socket).await;
                    core.disconnect();
                    subscribers.clear();
                }
                reply.send(result);
            }
        }
    }
    close(&mut socket).await;
}

async fn close(socket: &mut Option<QuicClient>) {
    if let Some(client) = socket.take() {
        client.shutdown().await;
    }
}

async fn restore(
    config: &QuicConnectionConfig,
    core: &mut client_core::ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> Result<(QuicClient, WorkspaceId, SessionId), BackendServiceError> {
    timeout(
        Duration::from_secs(30),
        restore_inner(config, core, subscribers),
    )
    .await
    .unwrap_or(Err(BackendServiceError::Unavailable))
}

async fn restore_inner(
    config: &QuicConnectionConfig,
    core: &mut client_core::ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> Result<(QuicClient, WorkspaceId, SessionId), BackendServiceError> {
    let (mut client, hello) = config
        .authenticate()
        .await
        .map_err(|error| BackendServiceError::Connection(error.to_string()))?;
    let session_id = hello.session_id.clone();
    core.connected()
        .map_err(|_| BackendServiceError::Unavailable)?;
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
                        BackendServiceError::Connection(
                            "HostにWorkspaceが登録されていません".to_owned(),
                        )
                    })?,
                _ => {
                    return Err(BackendServiceError::Connection(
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
        return Err(BackendServiceError::Connection(
            "Workspace接続が拒否されました".to_owned(),
        ));
    }
    // 再接続時は資源へのattachmentを復元する。更新要求の再送はしない。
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
    if !matches!(snapshot, ResponseBody::SnapshotResync(_)) {
        return Err(BackendServiceError::Connection(
            "snapshot取得が拒否されました".to_owned(),
        ));
    }
    Ok((client, workspace, session_id))
}

fn publish(subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>, event: EventEnvelope) {
    // 欠落時はreceiverを切断し、既存のsnapshot復旧へ移行させる。
    subscribers.retain(|sender| sender.try_send(event.clone()).is_ok());
}

async fn exchange(
    client: &mut QuicClient,
    body: RequestBody,
    core: &mut client_core::ClientCore,
    subscribers: &mut Vec<mpsc::SyncSender<EventEnvelope>>,
) -> Result<ResponseBody, BackendServiceError> {
    let (request, mut reply) = core
        .begin(body)
        .map_err(|_| BackendServiceError::Unavailable)?;
    let result = timeout(Duration::from_secs(35), async {
        client
            .send(&request)
            .await
            .map_err(|error| BackendServiceError::Connection(error.to_string()))?;
        loop {
            let message = client
                .recv()
                .await
                .map_err(|error| BackendServiceError::Connection(error.to_string()))?;
            if let Some(event) = core
                .receive(message)
                .map_err(|_| BackendServiceError::Unavailable)?
            {
                publish(subscribers, event);
            }
            match reply.try_recv() {
                Ok(Some(Ok(body))) => {
                    return Ok(body);
                }
                Ok(None) => {}
                _ => return Err(BackendServiceError::Unavailable),
            }
        }
    })
    .await;
    result.unwrap_or(Err(BackendServiceError::Unavailable))
}
