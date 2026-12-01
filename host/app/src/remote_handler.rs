use crate::BackendHost;
use backend_state::{BackendServiceError, BackendSession, BackendStateError};
use client_api::*;
use remote::{
    BackendRemoteHandler, RemoteRequestHandler, RemoteResponseFuture, RemoteSubscriptionFuture,
    SessionGrant, SharedRemoteAuth,
};
use std::path::Path;

pub struct HostRemoteHandler {
    host: BackendHost,
    inner: BackendRemoteHandler,
    auth: Option<SharedRemoteAuth>,
}
impl HostRemoteHandler {
    pub fn new(host: BackendHost) -> Self {
        let inner =
            BackendRemoteHandler::new(host.service()).with_git_extension(host.git_extension_id());
        Self {
            host,
            inner,
            auth: None,
        }
    }

    /// managed Host が所有する認証サービスを管理操作へ公開する。
    pub fn with_auth(mut self, auth: SharedRemoteAuth) -> Self {
        self.auth = Some(auth);
        self
    }
}
impl RemoteRequestHandler for HostRemoteHandler {
    fn handle(&self, grant: SessionGrant, request: RequestEnvelope) -> RemoteResponseFuture<'_> {
        // 拡張イベントの発行は handler でも capability を検証してから backend へ渡す。
        // session 層の authorize_request と同じく extensions.execute（または host.manage）。
        if matches!(request.body, RequestBody::HostExtensionEvent(_)) {
            let allowed = grant.capabilities().iter().any(|capability| {
                matches!(
                    capability.as_str(),
                    capability::EXTENSIONS_EXECUTE | capability::HOST_MANAGE
                )
            });
            if !allowed {
                let id = request.request_id.clone();
                return Box::pin(async move {
                    ResponseEnvelope {
                        request_id: id,
                        body: error(FORBIDDEN),
                    }
                });
            }
            // Git 拡張のイベントは拡張ホストの broker だけが発行する。wire の
            // `host.extensions.event` は extension_id を自由に指定できるため、
            // Client が lapis.git を名乗って Git UI に任意の status を流せないようにする。
            if let RequestBody::HostExtensionEvent(event) = &request.body
                && is_git_extension_event(event, self.host.git_extension_id().as_deref())
            {
                let id = request.request_id.clone();
                return Box::pin(async move {
                    ResponseEnvelope {
                        request_id: id,
                        body: web_error(
                            "Git 拡張のイベントは拡張ホストからのみ発行できます".to_owned(),
                        ),
                    }
                });
            }
            return self.inner.handle(grant, request);
        }
        if !matches!(
            request.body,
            RequestBody::HostRegister(_)
                | RequestBody::HostWorktree(_)
                | RequestBody::HostInvite(_)
                | RequestBody::HostDeviceList(_)
                | RequestBody::HostDeviceRevoke(_)
                | RequestBody::HostExtensions(_)
                | RequestBody::HostExtensionSetEnabled(_)
                | RequestBody::HostExtensionCapabilities(_)
                | RequestBody::HostExtensionSetCapability(_)
                | RequestBody::HostExtensionDispatch(_)
                | RequestBody::DocumentRelocate(_)
                | RequestBody::Terminal(_)
        ) {
            return self.inner.handle(grant, request);
        }
        let host = self.host.clone();
        let auth = self.auth.clone();
        Box::pin(async move {
            let id = request.request_id.clone();
            // 拡張の宣言は通常の Client が表示に使う。`host.manage` は要求せず、
            // 読み取り専用の capability だけで許可する。
            let allowed = if matches!(
                request.body,
                RequestBody::HostExtensions(_) | RequestBody::HostExtensionCapabilities(_)
            ) {
                grant
                    .capabilities()
                    .iter()
                    .any(|capability| capability.as_str() == capability::EXTENSIONS_READ)
            } else if matches!(request.body, RequestBody::HostExtensionDispatch(_)) {
                grant.capabilities().iter().any(|capability| {
                    matches!(
                        capability.as_str(),
                        capability::EXTENSIONS_EXECUTE | capability::HOST_MANAGE
                    )
                })
            } else if matches!(request.body, RequestBody::Terminal(_)) {
                grant
                    .capabilities()
                    .iter()
                    .any(|capability| capability.as_str() == capability::WORKSPACE_TERMINAL)
            } else if matches!(
                request.body,
                RequestBody::HostExtensionSetEnabled(_)
                    | RequestBody::HostExtensionSetCapability(_)
            ) {
                grant.capabilities().iter().any(|capability| {
                    matches!(
                        capability.as_str(),
                        capability::EXTENSIONS_MANAGE | capability::HOST_MANAGE
                    )
                })
            } else {
                let owner = grant
                    .capabilities()
                    .iter()
                    .any(|capability| capability.as_str() == capability::HOST_MANAGE);
                owner
                    || (matches!(request.body, RequestBody::HostRegister(_))
                        && grant.capabilities().iter().any(|capability| {
                            capability.as_str() == capability::WORKSPACES_REGISTER
                        }))
            };
            if !allowed {
                return ResponseEnvelope {
                    request_id: id,
                    body: error(FORBIDDEN),
                };
            }
            let body = tokio::task::spawn_blocking(move || {
                match request.body {
                    RequestBody::HostDeviceList(_) => {
                        let Some(auth) = auth else {
                            return error(UNSUPPORTED);
                        };
                        let Ok(auth) = auth.lock() else {
                            return error(INTERNAL);
                        };
                        let current_client = auth.session_client_id(grant.session_id());
                        let devices = auth
                            .devices()
                            .into_iter()
                            .map(|device| {
                                let is_current = current_client == Some(device.client_id.as_str());
                                HostDevice {
                                    id: device.id,
                                    client_id: device.client_id,
                                    name: device.name,
                                    kind: device.kind,
                                    status: match device.status {
                                        backend_state::DeviceStatus::Pending => "pending",
                                        backend_state::DeviceStatus::Approved => "approved",
                                        backend_state::DeviceStatus::Revoked => "revoked",
                                    }
                                    .to_owned(),
                                    last_seen_at: device.last_seen_at,
                                    is_current,
                                }
                            })
                            .collect();
                        ResponseBody::HostDeviceList(HostDeviceListResponse { devices })
                    }
                    RequestBody::HostDeviceRevoke(request) => {
                        let Some(auth) = auth else {
                            return error(UNSUPPORTED);
                        };
                        let Ok(mut auth) = auth.lock() else {
                            return error(INTERNAL);
                        };
                        // 自身の端末を失効させると Host 管理 credential を失い、
                        // 再起動まで操作できなくなるため Host 側でも拒否する。
                        let current = auth
                            .session_client_id(grant.session_id())
                            .map(str::to_owned);
                        if let Some(current) = current
                            && auth.devices().iter().any(|device| {
                                device.id == request.device_id && device.client_id == current
                            })
                        {
                            return error(INVALID_REQUEST);
                        }
                        match auth.revoke_device_and_persist(&request.device_id) {
                            Ok(revoked) => {
                                ResponseBody::HostDeviceRevoke(HostDeviceRevokeResponse { revoked })
                            }
                            Err(_) => error(INTERNAL),
                        }
                    }
                    RequestBody::HostInvite(_) => {
                        let Some(auth) = auth else {
                            return error(UNSUPPORTED);
                        };
                        let Ok(mut auth) = auth.lock() else {
                            return error(INTERNAL);
                        };
                        match auth.begin_user_session_pairing(grant.workspace_id().clone()) {
                            Ok(token) => {
                                use std::fmt::Write;
                                let mut encoded = String::with_capacity(64);
                                for byte in token.secret_bytes() {
                                    write!(encoded, "{byte:02x}").expect("string formatting");
                                }
                                ResponseBody::HostInvite(HostInviteResponse { token: encoded })
                            }
                            Err(_) => error(INTERNAL),
                        }
                    }
                    RequestBody::HostExtensions(_) => match host.extensions() {
                        Ok(list) => ResponseBody::HostExtensions(list),
                        Err(message) => web_error(message),
                    },
                    RequestBody::HostExtensionCapabilities(request) => {
                        match host.extension_capabilities(&request.id) {
                            Ok(response) => ResponseBody::HostExtensionCapabilities(response),
                            Err(message) => web_error(message),
                        }
                    }
                    RequestBody::HostExtensionSetCapability(request) => {
                        match host.set_extension_capability(&request) {
                            Ok(response) => ResponseBody::HostExtensionSetCapability(response),
                            Err(message) => web_error(message),
                        }
                    }
                    RequestBody::HostExtensionDispatch(request) => {
                        // 拡張 package の能力承認に加え、呼び出し元 Session がその能力を
                        // 持つことを要求する。read 無しの Session に status、write 無しの
                        // Session に変更操作を許さない（イベント redaction と同じ境界）。
                        if let Some(required) =
                            crate::extension_capabilities::required_capability(&request)
                            && !grant
                                .capabilities()
                                .iter()
                                .any(|capability| capability.as_str() == required)
                        {
                            return web_error(format!("{required} is not granted to this session"));
                        }
                        // worktree の絶対 path は Host の管理操作だけが取得できる。
                        if request.operation == crate::extension_capabilities::WORKTREE_OPERATION
                            && !grant
                                .capabilities()
                                .iter()
                                .any(|capability| capability.as_str() == capability::HOST_MANAGE)
                        {
                            return error(FORBIDDEN);
                        }
                        match host.dispatch_extension(
                            &request,
                            grant.session_id(),
                            grant.workspace_id(),
                        ) {
                            Ok(response) => ResponseBody::HostExtensionDispatch(response),
                            Err(message) => web_error(public_dispatch_error(&message)),
                        }
                    }
                    RequestBody::Terminal(request) => crate::host_terminals::dispatch(
                        &host,
                        grant.session_id(),
                        grant.workspace_id(),
                        request,
                    ),
                    RequestBody::HostExtensionSetEnabled(request) => {
                        if extensions_entry::ExtensionPackageId::try_new(&request.id).is_err() {
                            return error(INVALID_REQUEST);
                        }
                        match host.set_extension_enabled(&request.id, request.enabled) {
                            Ok(Some(_)) => ResponseBody::HostExtensionSetEnabled(
                                HostExtensionSetEnabledResponse {
                                    id: request.id,
                                    enabled: request.enabled,
                                },
                            ),
                            Ok(None) => error(NOT_FOUND),
                            Err(message) => web_error(message),
                        }
                    }
                    RequestBody::HostWorktree(worktree) => {
                        // worktree の解決は git 拡張への汎用 dispatch 経由。
                        match host.worktree_path(
                            grant.session_id(),
                            grant.workspace_id(),
                            &worktree,
                        ) {
                            Ok(path) => match path.to_str() {
                                Some(path) => ResponseBody::HostWorktree(path.to_owned()),
                                None => error(INVALID_PATH),
                            },
                            Err(_) => error(NOT_FOUND),
                        }
                    }
                    RequestBody::HostRegister(input) => {
                        let root = Path::new(&input.root);
                        if !root.is_absolute() {
                            return error(INVALID_PATH);
                        }
                        match host.register_workspace(root) {
                            Ok(workspace_id) => ResponseBody::HostRegister(WorkspaceSummary {
                                workspace_id,
                                name: root
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned(),
                            }),
                            Err(problem) => service_error(problem),
                        }
                    }
                    RequestBody::DocumentRelocate(input) => {
                        // 管理権限に加え、移動元sessionがこのDocumentへattachしていることを確認。
                        let inspected = host.service().dispatch(
                            BackendSession::new(
                                grant.session_id().clone(),
                                grant.workspace_id().clone(),
                            ),
                            RequestEnvelope {
                                request_id: request.request_id,
                                body: RequestBody::DocumentInspect(DocumentInspectRequest {
                                    document_id: input.document_id.clone(),
                                }),
                            },
                        );
                        match inspected {
                            Ok(response)
                                if matches!(response.body, ResponseBody::DocumentInspect(_)) => {}
                            Ok(response) => return response.body,
                            Err(problem) => return service_error(problem),
                        }
                        match host.service().relocate_document(
                            grant.workspace_id().clone(),
                            input.destination_workspace,
                            input.document_id.clone(),
                            input.base_revision,
                            input.path,
                        ) {
                            Ok(()) => ResponseBody::DocumentRelocate(DocumentCloseResponse {
                                document_id: input.document_id,
                            }),
                            Err(problem) => service_error(problem),
                        }
                    }
                    _ => error(INTERNAL),
                }
            })
            .await
            .unwrap_or_else(|_| error(INTERNAL));
            ResponseEnvelope {
                request_id: id,
                body,
            }
        })
    }
    fn default_workspace(&self) -> Option<WorkspaceId> {
        self.host.default_workspace()
    }
    fn subscribe(&self, grant: SessionGrant) -> RemoteSubscriptionFuture<'_> {
        self.inner.subscribe(grant)
    }
    fn disconnect(&self, grant: &SessionGrant) {
        self.host
            .extension_session_disconnected(grant.session_id(), grant.workspace_id());
        // PTY は残し、切断した接続の操作権だけを解放して再アタッチできるようにする。
        if let Err(error) = self
            .host
            .terminals_service()
            .release_session(grant.session_id().as_str())
        {
            eprintln!("Terminal の操作権を解放できません: {error}");
        }
        self.inner.disconnect(grant);
    }
}
fn error(code: &str) -> ResponseBody {
    ResponseBody::Error(ProtocolError::new(
        ErrorCode::try_new(code).expect("built-in error"),
    ))
}

fn web_error(message: String) -> ResponseBody {
    ResponseBody::Error(
        ProtocolError::new(ErrorCode::try_new(INTERNAL).expect("built-in error"))
            .with_detail(message),
    )
}
fn service_error(problem: BackendServiceError) -> ResponseBody {
    match problem {
        BackendServiceError::State(BackendStateError::RevisionConflict(conflict)) => {
            ResponseBody::Error(ProtocolError::revision_conflict(conflict))
        }
        BackendServiceError::State(BackendStateError::Document(problem))
            if problem.kind() == document::DocumentErrorKind::Conflict =>
        {
            error("document_conflict")
        }
        _ => error(INTERNAL),
    }
}

/// Client が Git 拡張の event を発行しようとしているか。broker 以外を通さない。
fn is_git_extension_event(
    event: &client_api::HostExtensionEventRequest,
    git_extension: Option<&str>,
) -> bool {
    event.extension_id == crate::extension_capabilities::GIT_EXTENSION_ID
        || git_extension.is_some_and(|git| git == event.extension_id)
}

/// 拡張のエラー文字列を client 向けの固定文言へ写す。
///
/// 拡張は `{"kind": "...", "message": "<git stderr や絶対 path>"}` を返す。
/// message は Host 内部の診断にだけ使い、wire の detail には出さない。
fn public_dispatch_error(message: &str) -> String {
    let kind = serde_json::from_str::<serde_json::Value>(message)
        .ok()
        .and_then(|value| {
            value
                .get("kind")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
    match kind.as_deref() {
        Some("not_repository") => "対象は Git リポジトリではありません".to_owned(),
        Some("conflict") => "操作が競合しています".to_owned(),
        Some("invalid_output") => "拡張の応答が不正です".to_owned(),
        Some("forbidden") => "この操作は承認されていません".to_owned(),
        Some("io") => "操作に失敗しました".to_owned(),
        Some(_) => "拡張の操作に失敗しました".to_owned(),
        // Host が作った固定文言（未登録・未接続など）はそのまま返す。
        None => message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{is_git_extension_event, public_dispatch_error};
    use client_api::HostExtensionEventRequest;

    fn event(extension_id: &str) -> HostExtensionEventRequest {
        HostExtensionEventRequest {
            workspace_id: client_api::WorkspaceId::try_new("workspace").unwrap(),
            extension_id: extension_id.to_owned(),
            topic: "git.status_changed".to_owned(),
            payload: client_api::ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
        }
    }

    #[test]
    fn only_the_broker_can_publish_as_the_git_extension() {
        assert!(is_git_extension_event(
            &event("lapis.git"),
            Some("lapis.git")
        ));
        assert!(!is_git_extension_event(
            &event("other.git"),
            Some("lapis.git")
        ));
        // Git 拡張が起動していなくても lapis.git の偽装は拒否する。
        assert!(is_git_extension_event(&event("lapis.git"), None));
    }

    #[test]
    fn extension_error_details_are_not_forwarded() {
        let leaked = r#"{"kind":"io","message":"C:\\secret\\repo: fatal: not a git repository"}"#;
        let public = public_dispatch_error(leaked);
        assert_eq!(public, "操作に失敗しました");
        assert!(!public.contains("secret"));

        assert_eq!(
            public_dispatch_error(
                r#"{"kind":"forbidden","message":"workspace.git.read is not approved"}"#
            ),
            "この操作は承認されていません"
        );
        // Host 自身の固定文言はそのまま返す。
        assert_eq!(
            public_dispatch_error("拡張が dispatch 契約を宣言していません"),
            "拡張が dispatch 契約を宣言していません"
        );
    }
}
