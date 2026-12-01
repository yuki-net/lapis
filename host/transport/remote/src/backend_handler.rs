use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use backend_state::{BackendEventSink, BackendService, BackendSession};
use client_api::{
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
    /// 起動時に確定した Git 拡張の package id。イベントの伏せ字をこの id で判定する。
    git_extension: Option<Arc<str>>,
}

impl BackendRemoteHandler {
    pub fn new(backend: BackendService) -> Self {
        Self {
            backend,
            pending_subscriptions: Arc::new(Mutex::new(HashMap::new())),
            git_extension: None,
        }
    }

    /// Git 拡張の package id を渡す。Host は起動時に `workspace.git.read` を宣言する
    /// package から id を解決する。イベント redaction はこの id だけを対象にする。
    pub fn with_git_extension(mut self, id: Option<String>) -> Self {
        self.git_extension = id.map(Arc::from);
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
            .any(|capability| capability.as_str() == client_api::capability::WORKSPACES_SWITCH);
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
            &client_api::CapabilityId::try_new("workspace.git.read").expect("valid capability"),
        );
        // view state 共有の購読と同じく、読取りには workspace.sync を要求する。
        let can_read_view = grant.capabilities().contains(
            &client_api::CapabilityId::try_new(client_api::capability::WORKSPACE_SYNC)
                .expect("valid capability"),
        );
        let pending_subscriptions = self.pending_subscriptions.clone();
        let git_extension = self.git_extension.clone();
        Box::pin(async move {
            let receiver = opens_workspace.then(|| {
                let (sender, receiver) = tokio::sync::mpsc::channel(REMOTE_EVENT_QUEUE_CAPACITY);
                (
                    Arc::new(TokioEventSink {
                        sender,
                        can_read_git,
                        can_read_view,
                        git_extension,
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
    git_extension: Option<Arc<str>>,
}

impl BackendEventSink for TokioEventSink {
    fn try_send(&self, mut event: EventEnvelope) -> bool {
        // 拡張イベントは汎用だが、Git 拡張の内容は workspace.git.read の承認が
        // ある Session にだけ渡す。連番は保ったまま内容だけを伏せる。
        if !self.can_read_git
            && let client_api::EventBody::ExtensionEvent {
                workspace_id,
                extension_id,
                topic,
                ..
            } = &event.body
            && is_git_extension_event(self.git_extension.as_deref(), extension_id, topic)
        {
            event.body = client_api::EventBody::WorkspaceChanged {
                workspace_id: workspace_id.clone(),
            };
        }
        // 配信自体を止めると event 連番が欠番になり Client が切断するため、
        // 権限が無い Session にも連番を保ったまま内容だけを伏せた event を送る。
        if !self.can_read_view
            && let client_api::EventBody::WorkspaceViewChanged {
                workspace_id,
                revision,
                ..
            } = &event.body
        {
            event.body = client_api::EventBody::WorkspaceViewChanged {
                workspace_id: workspace_id.clone(),
                revision: *revision,
                view: None,
            };
        }
        self.sender.try_send(event).is_ok()
    }
}

/// このイベントが Git 拡張の内容か。Git 拡張の id を起動時に解決できなかった
/// 場合も `git.*` topic は伏せる（fail-closed）。解決できた場合はその id だけを
/// 対象にし、id を変えた package でも動くようにする。
fn is_git_extension_event(git_extension: Option<&str>, extension_id: &str, topic: &str) -> bool {
    match git_extension {
        Some(git) => git == extension_id,
        None => topic.starts_with("git."),
    }
}

fn internal_error(request_id: client_api::RequestId) -> ResponseEnvelope {
    ResponseEnvelope {
        request_id,
        body: ResponseBody::Error(ProtocolError::new(
            ErrorCode::try_new(INTERNAL).expect("built-in error code must be valid"),
        )),
    }
}

#[cfg(test)]
mod tests;
