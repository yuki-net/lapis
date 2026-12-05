//! QUIC 無しの HostRemoteHandler 検証で共有する fixture。
//!
//! `remote_auth.rs` / `remote_extensions.rs` から使う。server も証明書も張らず、
//! handler を直接駆動する。

// test target ごとに使う helper が異なるため、未使用分は許す。
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use host_app::{BackendHost, HostRemoteHandler, InvitationMaterial};
use host_remote::{
    AuthConfig, AuthPolicy, CredentialHandle, CredentialLifetime, PairingLifetime, RemoteAuth,
    RemoteRequestHandler, SessionGrant, SharedRemoteAuth,
};
use protocol_wire::*;

pub struct Env {
    pub state: tempfile::TempDir,
    pub _root: tempfile::TempDir,
    pub _host: BackendHost,
    pub auth: SharedRemoteAuth,
    pub handler: HostRemoteHandler,
    pub invitation: Arc<InvitationMaterial>,
    pub workspace: WorkspaceId,
}

pub fn env() -> Env {
    let state = tempfile::tempdir().unwrap();
    let host = BackendHost::start_with_state_directory(state.path().to_owned()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let workspace = host.register_workspace(root.path()).unwrap();
    let mut auth = RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(300).unwrap(),
            CredentialLifetime::new(3600).unwrap(),
        ),
        AuthPolicy::new(owner_capabilities()),
    );
    auth.set_workspace_resolver(Arc::new(host.clone()));
    auth.enable();
    let auth = Arc::new(Mutex::new(auth));
    // 待受を張らないため、案内先は実際に待ち受けた Host を模した値にする。
    let invitation = Arc::new(InvitationMaterial::new(b"certificate"));
    invitation.settle(vec![
        "100.64.1.23:4787".parse().unwrap(),
        "192.168.1.5:4787".parse().unwrap(),
    ]);
    let handler = HostRemoteHandler::new(host.clone())
        .with_auth(auth.clone())
        .with_invitation(invitation.clone());
    Env {
        state,
        _root: root,
        _host: host,
        auth,
        handler,
        invitation,
        workspace,
    }
}

pub fn hello(id: &str) -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(id).unwrap(),
        client_name: id.to_owned(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: host_app::supported_capabilities(),
    }
}

pub fn owner_capabilities() -> CapabilitySet {
    CapabilitySet::try_new(
        host_app::supported_capabilities()
            .iter()
            .cloned()
            .chain([CapabilityId::try_new(capability::HOST_MANAGE).unwrap()]),
    )
    .unwrap()
}

#[derive(Clone, Copy)]
pub enum Scope {
    Workspace,
    User,
    Owner,
}

/// pairing token を消費して credential と session grant を作る。接続は張らない。
/// 端末の kind は pairing 時の hello から取るため、実接続の pair と同じ経路にする。
pub fn grant(
    env: &Env,
    scope: Scope,
    client: &str,
    requested: &CapabilitySet,
) -> (CredentialHandle, SessionGrant) {
    let mut auth = env.auth.lock().unwrap();
    let token = match scope {
        Scope::Workspace => auth.begin_pairing(env.workspace.clone()).unwrap(),
        Scope::User => auth
            .begin_user_session_pairing(env.workspace.clone())
            .unwrap(),
        Scope::Owner => auth.begin_owner_pairing(env.workspace.clone()).unwrap(),
    };
    let mut identity = hello(client);
    identity.requested_capabilities = requested.clone();
    auth.complete_pairing_and_authenticate(&token, &identity, None, requested)
        .unwrap()
}

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

pub fn handle(
    rt: &tokio::runtime::Runtime,
    env: &Env,
    grant: &SessionGrant,
    number: u64,
    body: RequestBody,
) -> ResponseBody {
    rt.block_on(env.handler.handle(
        grant.clone(),
        RequestEnvelope {
            request_id: RequestId::try_new(format!("request-{number}")).unwrap(),
            body,
        },
    ))
    .body
}

pub fn forbidden(body: ResponseBody) -> bool {
    matches!(body, ResponseBody::Error(ref error) if error.code.as_str() == FORBIDDEN)
}
