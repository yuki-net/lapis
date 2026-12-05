use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use host_runtime::{BackendEventSink, BackendService, BackendSession};
use protocol_wire::{
    ErrorCode, EventEnvelope, INTERNAL, ProtocolError, RequestBody, RequestEnvelope, ResponseBody,
    ResponseEnvelope, SessionId,
};

use crate::{
    RemoteEventReceiver, RemoteRequestHandler, RemoteResponseFuture, RemoteSubscriptionError,
    RemoteSubscriptionFuture, SessionGrant,
};

const REMOTE_EVENT_QUEUE_CAPACITY: usize = 64;

#[derive(Clone)]
pub struct BackendRemoteHandler {
    backend: BackendService,
    pending_subscriptions: Arc<Mutex<HashMap<SessionId, RemoteEventReceiver>>>,
    /// `workspace.git.read` を宣言した package id。イベントの伏せ字をこの集合で判定する。
    /// 空なら Git 拡張が無いものとして `git.*` topic を fail-closed で伏せる。
    git_extensions: Vec<Arc<str>>,
}

impl BackendRemoteHandler {
    pub fn new(backend: BackendService) -> Self {
        Self {
            backend,
            pending_subscriptions: Arc::new(Mutex::new(HashMap::new())),
            git_extensions: Vec::new(),
        }
    }

    /// Git 拡張として扱う package id を渡す。Host は起動時に `workspace.git.read` を
    /// 宣言した全 package を渡す。イベント redaction はこの集合の全てを対象にする。
    pub fn with_git_extensions(mut self, ids: impl IntoIterator<Item = String>) -> Self {
        self.git_extensions = ids.into_iter().map(Arc::from).collect();
        self
    }
}

impl RemoteRequestHandler for BackendRemoteHandler {
    fn handle(&self, grant: SessionGrant, request: RequestEnvelope) -> RemoteResponseFuture<'_> {
        let backend = self.backend.clone();
        let cleanup_backend = self.backend.clone();
        let request_id = request.request_id.clone();
        // `workspace.switch` は Workspace 一覧・登録と、同一接続での Workspace 切替を許可する。
        let may_switch = grant
            .capabilities()
            .iter()
            .any(|capability| capability.as_str() == protocol_wire::capability::WORKSPACES_SWITCH);
        // Workspace へ接続する要求だけは、切替権限を持つ Session に限り要求先を
        // Session の接続先として扱う。接続中の Workspace かどうかは Runtime が判定する。
        let session_workspace = match (&request.body, may_switch) {
            (RequestBody::WorkspaceConnect(connect), true) => connect.workspace_id.clone(),
            _ => grant.workspace_id().clone(),
        };
        let session = BackendSession::new(grant.session_id().clone(), session_workspace)
            .with_user_workspace_listing(may_switch);
        let opens_workspace = matches!(&request.body, RequestBody::WorkspaceConnect(_));
        let can_read_git = grant.capabilities().contains(
            &protocol_wire::CapabilityId::try_new("workspace.git.read").expect("valid capability"),
        );
        // view state 共有の購読と同じく、読取りには workspace.sync を要求する。
        let can_read_view = grant.capabilities().contains(
            &protocol_wire::CapabilityId::try_new(protocol_wire::capability::WORKSPACE_SYNC)
                .expect("valid capability"),
        );
        // Terminal の出力は要求への応答ではなく event で届くため、`terminal` request と
        // 同じ capability を持たない Session には内容を伏せる。
        let can_read_terminal = grant.capabilities().contains(
            &protocol_wire::CapabilityId::try_new(protocol_wire::capability::WORKSPACE_TERMINAL)
                .expect("valid capability"),
        );
        let pending_subscriptions = self.pending_subscriptions.clone();
        let git_extensions = self.git_extensions.clone();
        Box::pin(async move {
            let receiver = opens_workspace.then(|| {
                let (sender, receiver) = tokio::sync::mpsc::channel(REMOTE_EVENT_QUEUE_CAPACITY);
                (
                    Arc::new(TokioEventSink {
                        sender,
                        can_read_git,
                        can_read_view,
                        can_read_terminal,
                        git_extensions,
                    }) as Arc<dyn BackendEventSink>,
                    receiver,
                )
            });
            let sink = receiver.as_ref().map(|(sink, _)| sink.clone());
            let dispatched = tokio::task::spawn_blocking(move || match sink {
                Some(sink) => backend.dispatch_with_subscription(session, request, sink),
                None => backend.dispatch(session, request),
            })
            .await;
            match dispatched {
                Ok(Ok(response)) => {
                    if matches!(&response.body, ResponseBody::WorkspaceConnect(_))
                        && let Some((_, receiver)) = receiver
                    {
                        let session_id = grant.session_id().clone();
                        if let Ok(mut pending) = pending_subscriptions.lock() {
                            pending.insert(session_id, RemoteEventReceiver::new(receiver));
                        } else {
                            let _ = cleanup_backend.disconnect(session_id);
                            return internal_error(request_id);
                        }
                    }
                    response
                }
                Ok(Err(_)) | Err(_) => internal_error(request_id),
            }
        })
    }

    fn disconnect(&self, grant: &SessionGrant) {
        if let Ok(mut pending) = self.pending_subscriptions.lock() {
            pending.remove(grant.session_id());
        }
        let _ = self.backend.disconnect(grant.session_id().clone());
    }

    fn subscribe(&self, grant: SessionGrant) -> RemoteSubscriptionFuture<'_> {
        let receiver = self
            .pending_subscriptions
            .lock()
            .map_err(|_| RemoteSubscriptionError)
            .and_then(|mut pending| {
                pending
                    .remove(grant.session_id())
                    .ok_or(RemoteSubscriptionError)
            });
        Box::pin(async move { receiver.map(Some) })
    }
}

struct TokioEventSink {
    sender: tokio::sync::mpsc::Sender<EventEnvelope>,
    can_read_git: bool,
    can_read_view: bool,
    can_read_terminal: bool,
    git_extensions: Vec<Arc<str>>,
}

impl BackendEventSink for TokioEventSink {
    fn try_send(&self, mut event: EventEnvelope) -> bool {
        // 拡張イベントは汎用だが、Git 拡張の内容は workspace.git.read の承認が
        // ある Session にだけ渡す。連番は保ったまま内容だけを伏せる。
        if !self.can_read_git
            && let protocol_wire::EventBody::ExtensionEvent {
                workspace_id,
                extension_id,
                topic,
                ..
            } = &event.body
            && is_git_extension_event(&self.git_extensions, extension_id, topic)
        {
            event.body = protocol_wire::EventBody::WorkspaceChanged {
                workspace_id: workspace_id.clone(),
            };
        }
        // 配信自体を止めると event 連番が欠番になり Client が切断するため、
        // 権限が無い Session にも連番を保ったまま内容だけを伏せた event を送る。
        if !self.can_read_view
            && let protocol_wire::EventBody::WorkspaceViewChanged {
                workspace_id,
                revision,
                ..
            } = &event.body
        {
            event.body = protocol_wire::EventBody::WorkspaceViewChanged {
                workspace_id: workspace_id.clone(),
                revision: *revision,
                view: None,
            };
        }
        // Terminal の画面内容は workspace.terminal を持つ Session にだけ渡す。
        if !self.can_read_terminal
            && let protocol_wire::EventBody::TerminalOutput { workspace_id, .. } = &event.body
        {
            event.body = protocol_wire::EventBody::WorkspaceChanged {
                workspace_id: workspace_id.clone(),
            };
        }
        self.sender.try_send(event).is_ok()
    }
}

/// このイベントが Git 拡張の内容か。`workspace.git.read` を宣言した package が
/// 無ければ `git.*` topic を伏せる（fail-closed）。宣言がある場合は、宣言した
/// 全ての id を対象にし、複数宣言でも redaction をすり抜けさせない。
fn is_git_extension_event(git_extensions: &[Arc<str>], extension_id: &str, topic: &str) -> bool {
    if git_extensions.is_empty() {
        return topic.starts_with("git.");
    }
    git_extensions
        .iter()
        .any(|git| git.as_ref() == extension_id)
}

fn internal_error(request_id: protocol_wire::RequestId) -> ResponseEnvelope {
    ResponseEnvelope {
        request_id,
        body: ResponseBody::Error(ProtocolError::new(
            ErrorCode::try_new(INTERNAL).expect("built-in error code must be valid"),
        )),
    }
}

#[cfg(test)]
mod tests;
