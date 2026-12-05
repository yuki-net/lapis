pub(super) use std::time::Duration;

pub(super) use crate::{
    AuthConfig, AuthPolicy, CredentialLifetime, PairingLifetime, RemoteResponseFuture,
};
pub(super) use protocol_wire::{
    CapabilityId, CapabilitySet, ClientId, ClientKind, HelloRequest, OidcClientConfig,
    ProtocolRange, RequestBody, RequestId, ResponseBody, WorkspaceId, WorkspaceListRequest,
    WorkspaceListResponse, capability,
};

pub(super) use super::super::*;

pub(crate) struct ListHandler;

impl RemoteRequestHandler for ListHandler {
    fn handle(
        &self,
        _session: SessionGrant,
        request: RequestEnvelope,
    ) -> crate::RemoteResponseFuture<'_> {
        Box::pin(async move {
            ResponseEnvelope {
                request_id: request.request_id,
                body: ResponseBody::WorkspaceList(WorkspaceListResponse {
                    workspaces: Vec::new(),
                }),
            }
        })
    }
}

pub(crate) struct PendingHandler;

impl RemoteRequestHandler for PendingHandler {
    fn handle(
        &self,
        _session: SessionGrant,
        _request: RequestEnvelope,
    ) -> crate::RemoteResponseFuture<'_> {
        Box::pin(std::future::pending())
    }
}

pub(crate) struct DefaultWorkspaceHandler;

impl RemoteRequestHandler for DefaultWorkspaceHandler {
    fn handle(
        &self,
        session: SessionGrant,
        request: RequestEnvelope,
    ) -> crate::RemoteResponseFuture<'_> {
        ListHandler.handle(session, request)
    }

    fn default_workspace(&self) -> Option<WorkspaceId> {
        WorkspaceId::try_new("workspace-1").ok()
    }
}

pub(super) fn auth() -> SharedRemoteAuth {
    let capability = CapabilityId::try_new(capability::WORKSPACES).unwrap();
    let config = AuthConfig::new(
        PairingLifetime::new(Duration::from_secs(30).as_secs()).unwrap(),
        CredentialLifetime::new(Duration::from_secs(300).as_secs()).unwrap(),
    )
    .with_auto_approve_oidc_devices(true);
    let mut auth = RemoteAuth::system(
        config,
        AuthPolicy::new(CapabilitySet::try_new([capability]).unwrap()),
    );
    auth.enable();
    Arc::new(Mutex::new(auth))
}

pub(super) fn hello() -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new("mobile-1").unwrap(),
        client_name: "Mobile".to_owned(),
        client_kind: ClientKind::Android,
        requested_capabilities: CapabilitySet::try_new([CapabilityId::try_new(
            capability::WORKSPACES,
        )
        .unwrap()])
        .unwrap(),
    }
}

pub(super) fn oidc_client() -> OidcClientConfig {
    OidcClientConfig {
        issuer: "https://idp.example".to_owned(),
        client_id: "snowfairy".to_owned(),
        scopes: vec!["openid".to_owned(), "profile".to_owned()],
    }
}

pub(super) fn oidc_auth() -> SharedRemoteAuth {
    let auth = auth();
    auth.lock()
        .unwrap()
        .enable_oidc(Arc::new(crate::oidc::test_verifier()), oidc_client());
    auth
}

pub(super) fn list_request() -> RequestEnvelope {
    RequestEnvelope {
        request_id: RequestId::try_new("request-1").unwrap(),
        body: RequestBody::WorkspaceList(WorkspaceListRequest::default()),
    }
}

pub(super) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// WorkspaceConnect と FileTree にだけ応答する handler。切替の遷移を見るため。
pub(crate) struct EchoHandler;

impl RemoteRequestHandler for EchoHandler {
    fn handle(&self, _session: SessionGrant, request: RequestEnvelope) -> RemoteResponseFuture<'_> {
        Box::pin(async move {
            let body = match request.body {
                RequestBody::WorkspaceConnect(connect) => {
                    ResponseBody::WorkspaceConnect(protocol_wire::WorkspaceConnectResponse {
                        workspace: protocol_wire::WorkspaceSummary {
                            workspace_id: connect.workspace_id.clone(),
                            name: "ws".to_owned(),
                        },
                        identity: protocol_wire::WorkspaceIdentitySnapshot {
                            workspace_id: connect.workspace_id,
                            name: "ws".to_owned(),
                            root_name: "ws".to_owned(),
                        },
                    })
                }
                RequestBody::FileTree(tree) => {
                    ResponseBody::FileTree(protocol_wire::FileTreeResponse {
                        workspace_id: tree.workspace_id,
                        path: tree.path,
                        entries: Vec::new(),
                    })
                }
                _ => ResponseBody::WorkspaceList(WorkspaceListResponse {
                    workspaces: Vec::new(),
                }),
            };
            ResponseEnvelope {
                request_id: request.request_id,
                body,
            }
        })
    }
}

pub(super) fn request(id: &str, body: RequestBody) -> ClientMessage {
    ClientMessage::Request(RequestEnvelope {
        request_id: RequestId::try_new(id).unwrap(),
        body,
    })
}

pub(super) fn list_request_body() -> RequestBody {
    RequestBody::WorkspaceList(WorkspaceListRequest::default())
}

pub(crate) struct FixedResolver {
    pub(super) primary: WorkspaceId,
    pub(super) registered: Vec<WorkspaceId>,
}

impl crate::WorkspaceResolver for FixedResolver {
    fn host_id(&self) -> Option<String> {
        Some("host-1".to_owned())
    }

    fn host_name(&self) -> Option<String> {
        Some("test-host".to_owned())
    }

    fn primary_workspace(&self) -> Option<WorkspaceId> {
        Some(self.primary.clone())
    }

    fn contains(&self, workspace_id: &WorkspaceId) -> bool {
        self.registered.contains(workspace_id)
    }
}

pub(crate) struct NotifyingHandler {
    pub(super) disconnected: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl RemoteRequestHandler for NotifyingHandler {
    fn handle(&self, _session: SessionGrant, request: RequestEnvelope) -> RemoteResponseFuture<'_> {
        Box::pin(async move {
            ResponseEnvelope {
                request_id: request.request_id,
                body: ResponseBody::WorkspaceList(WorkspaceListResponse {
                    workspaces: Vec::new(),
                }),
            }
        })
    }

    fn disconnect(&self, _grant: &SessionGrant) {
        self.disconnected
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}
