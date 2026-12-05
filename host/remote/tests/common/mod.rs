//! 実接続テスト（quic_live.rs）で共有する fixture。
//!
//! 実際の QUIC server と証明書を必要とするテストだけがこれを使う。
//! 認可・失効・セッション境界などの純粋ロジックは socket も証明書も要らない
//! `src/` の単体テストが持つ。

// test target ごとに使う helper が異なるため、未使用分は許す。
#![allow(dead_code)]

use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use host_remote::*;
use host_runtime::{
    BackendService, BackendState, WorkspaceEntry, WorkspaceFileBackend, WorkspaceRegistration,
};
use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_wire::*;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

/// ファイル読み書きを伴わない workspace。dirty document は FS に触れないのでこれで足りる。
pub struct EmptyFiles;

impl DocumentRepository for EmptyFiles {
    fn read_file(&self, _path: &Path) -> Result<FileData, DocumentError> {
        Err(DocumentError::io("files are not used by this test"))
    }

    fn write_file(
        &self,
        _path: &Path,
        _content: &[u8],
        _expected: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        Err(DocumentError::io("files are not used by this test"))
    }

    fn fingerprint(&self, _path: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(None)
    }
}

impl WorkspaceFileBackend for EmptyFiles {
    fn create_directory(&self, _: &Path) -> Result<(), DocumentError> {
        Err(DocumentError::io("unsupported"))
    }

    fn list_children(&self, _: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }
}

pub fn live_capabilities() -> CapabilitySet {
    CapabilitySet::try_new([
        CapabilityId::try_new(capability::WORKSPACES).unwrap(),
        CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap(),
        CapabilityId::try_new(capability::WORKSPACE_SYNC).unwrap(),
        CapabilityId::try_new(capability::FILES_READ).unwrap(),
        CapabilityId::try_new(capability::DOCUMENTS_READ).unwrap(),
        CapabilityId::try_new(capability::DOCUMENTS_WRITE).unwrap(),
    ])
    .unwrap()
}

pub fn hello(id: &str) -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(id).unwrap(),
        client_name: id.to_owned(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: live_capabilities(),
    }
}

pub struct Live {
    pub auth: SharedRemoteAuth,
    pub cert: CertificateDer<'static>,
    pub tls: Tls13ServerConfig,
    pub workspace: WorkspaceId,
    pub _root: tempfile::TempDir,
    pub handler: Arc<BackendRemoteHandler>,
}

pub fn live_setup() -> Live {
    let root = tempfile::tempdir().unwrap();
    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let state = BackendState::new([WorkspaceRegistration::new(
        workspace.clone(),
        "Live",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    )])
    .unwrap();
    let handler = Arc::new(BackendRemoteHandler::new(
        BackendService::start(state).unwrap(),
    ));
    let mut auth = RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(300).unwrap(),
            CredentialLifetime::new(3600).unwrap(),
        ),
        AuthPolicy::new(live_capabilities()),
    );
    auth.enable();
    let auth = Arc::new(Mutex::new(auth));
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let cert = certified.cert.der().clone();
    let tls = tls13_server_config(
        vec![cert.clone()],
        PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into()),
    )
    .unwrap();
    Live {
        auth,
        cert,
        tls,
        workspace,
        _root: root,
        handler,
    }
}

impl Live {
    pub async fn bind_quic(&self) -> QuicServer {
        QuicServer::bind(
            "127.0.0.1:0".parse().unwrap(),
            self.tls.clone(),
            self.auth.clone(),
            self.handler.clone(),
            RemoteLimits::default(),
        )
        .await
        .unwrap()
    }
}

pub async fn recv(client: &mut QuicClient) -> ServerMessage {
    tokio::time::timeout(Duration::from_secs(10), client.recv())
        .await
        .unwrap()
        .unwrap()
}

pub async fn request(client: &mut QuicClient, number: u64, body: RequestBody) -> ResponseBody {
    let id = RequestId::try_new(format!("request-{number}")).unwrap();
    client
        .send(&ClientMessage::Request(RequestEnvelope {
            request_id: id.clone(),
            body,
        }))
        .await
        .unwrap();
    loop {
        match recv(client).await {
            ServerMessage::Response(response) => {
                assert_eq!(response.request_id, id);
                return response.body;
            }
            ServerMessage::Event(_) => {}
            _ => panic!("unexpected message"),
        }
    }
}

pub async fn connect_workspace(client: &mut QuicClient, workspace: &WorkspaceId) {
    let ResponseBody::WorkspaceConnect(_) = request(
        client,
        1,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: workspace.clone(),
        }),
    )
    .await
    else {
        panic!("workspace connect failed")
    };
    let ResponseBody::SnapshotResync(_) = request(
        client,
        0,
        RequestBody::SnapshotResync(SnapshotRequest {
            workspace_id: workspace.clone(),
            reason: SnapshotReason::Initial,
        }),
    )
    .await
    else {
        panic!("snapshot failed")
    };
}

pub async fn pair(live: &Live, address: SocketAddr, id: &str) -> (QuicClient, AcceptedResponse) {
    let mut client = QuicClient::connect(
        address,
        "localhost",
        live.cert.clone(),
        RemoteLimits::default(),
    )
    .await
    .unwrap();
    let token = live
        .auth
        .lock()
        .unwrap()
        .begin_pairing(live.workspace.clone())
        .unwrap();
    client
        .send(&ClientMessage::Auth(AuthRequest::pairing_token(
            hello(id),
            None,
            token.secret_bytes(),
        )))
        .await
        .unwrap();
    let ServerMessage::Accepted(paired) = recv(&mut client).await else {
        panic!("pairing failed")
    };
    (client, paired)
}
