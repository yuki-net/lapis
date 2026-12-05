//! QUIC 疎通スモークと idle timeout 回帰だけを置く。
//!
//! 認可・失効・セッション境界・拡張目録などの純粋ロジックは `remote` crate の
//! 単体テスト（`session.rs` / `auth.rs` / `authorization.rs`）と Host 側の
//! `tests/remote_auth.rs` が持ち、実接続が必要な transport 検証は
//! `host/remote/tests/quic_live.rs` が持つ。1 test ごとに
//! QUIC server と証明書を作るコストを払わないため。

use host_app::BackendHost;
use host_remote::*;
use protocol_wire::*;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

struct Fixture {
    _root: tempfile::TempDir,
    _state: tempfile::TempDir,
    _host: BackendHost,
    workspace: WorkspaceId,
    auth: SharedRemoteAuth,
    cert: CertificateDer<'static>,
    limits: RemoteLimits,
    server: QuicServer,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_limits(RemoteLimits::default()).await
    }
    /// limits を明示した fixture。idle timeout の回帰テストで使う。
    async fn with_limits(limits: RemoteLimits) -> Self {
        Self::build(|_| {}, false, limits).await
    }
    async fn build(
        setup: impl FnOnce(&std::path::Path),
        development: bool,
        limits: RemoteLimits,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        setup(state.path());
        let host = if development {
            BackendHost::start_development_with_state_directory(state.path().to_path_buf()).unwrap()
        } else {
            BackendHost::start_with_state_directory(state.path().to_path_buf()).unwrap()
        };
        let workspace = host.register_workspace(root.path()).unwrap();
        let mut auth = RemoteAuth::system(
            AuthConfig::new(
                PairingLifetime::new(300).unwrap(),
                CredentialLifetime::new(3600).unwrap(),
            ),
            AuthPolicy::new(
                CapabilitySet::try_new(
                    host_app::supported_capabilities()
                        .iter()
                        .cloned()
                        .chain([CapabilityId::try_new(capability::HOST_MANAGE).unwrap()]),
                )
                .unwrap(),
            ),
        );
        auth.set_workspace_resolver(Arc::new(host.clone()));
        auth.enable();
        let auth = Arc::new(Mutex::new(auth));
        let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
        let cert = certified.cert.der().clone();
        let tls = tls13_server_config(
            vec![cert.clone()],
            PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into()),
        )
        .unwrap();
        let invitation = Arc::new(host_app::InvitationMaterial::new(cert.as_ref()));
        let server = QuicServer::bind(
            "127.0.0.1:0".parse().unwrap(),
            tls,
            auth.clone(),
            Arc::new(
                host_app::HostRemoteHandler::new(host.clone())
                    .with_auth(auth.clone())
                    .with_invitation(invitation.clone()),
            ),
            limits,
        )
        .await
        .unwrap();
        invitation.settle(vec![server.listening_address().unwrap()]);
        Self {
            _root: root,
            _state: state,
            _host: host,
            workspace,
            auth,
            cert,
            limits,
            server,
        }
    }
    fn address(&self) -> SocketAddr {
        self.server.listening_address().unwrap()
    }
    async fn connect(&self) -> QuicClient {
        QuicClient::connect(self.address(), "localhost", self.cert.clone(), self.limits)
            .await
            .unwrap()
    }
    async fn pair(&self, id: &str) -> (QuicClient, AcceptedResponse) {
        let mut client = self.connect().await;
        let token = self
            .auth
            .lock()
            .unwrap()
            .begin_pairing(self.workspace.clone())
            .unwrap();
        client
            .send(&ClientMessage::Auth(AuthRequest::pairing_token(
                hello(id),
                None,
                token.secret_bytes(),
            )))
            .await
            .unwrap();
        let ServerMessage::Accepted(paired) = receive(&mut client).await else {
            panic!("pairing failed")
        };
        (client, paired)
    }
}

fn hello(id: &str) -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(id).unwrap(),
        client_name: id.to_owned(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: host_app::supported_capabilities(),
    }
}

async fn receive(client: &mut QuicClient) -> ServerMessage {
    tokio::time::timeout(Duration::from_secs(10), client.recv())
        .await
        .unwrap()
        .unwrap()
}

async fn request(client: &mut QuicClient, number: u64, body: RequestBody) -> ResponseBody {
    let id = RequestId::try_new(format!("request-{number}")).unwrap();
    client
        .send(&ClientMessage::Request(RequestEnvelope {
            request_id: id.clone(),
            body,
        }))
        .await
        .unwrap();
    loop {
        match receive(client).await {
            ServerMessage::Response(response) => {
                assert_eq!(response.request_id, id);
                return response.body;
            }
            ServerMessage::Event(_) => {}
            _ => panic!("unexpected message"),
        }
    }
}

async fn connect_workspace(client: &mut QuicClient, workspace: &WorkspaceId) -> WorkspaceSnapshot {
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
    let ResponseBody::SnapshotResync(response) = request(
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
    response.snapshot
}

/// QUIC 疎通スモーク: 接続 → ペアリング → credential での再認証 → 1 request 往復。
///
/// 認可・失効・セッション境界などの個別仕様は `remote` crate の単体テストと
/// Host 側の `tests/remote_auth.rs` が持つため、ここでは接続経路が生きていることだけを見る。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quic_connect_authenticate_and_one_request_round_trip() {
    let fixture = Fixture::new().await;
    let (client, mut paired) = fixture.pair("smoke").await;
    let mut issued = paired
        .credential
        .take()
        .expect("pairing issues a credential");
    let credential = issued.credential_id().unwrap();
    let secret = zeroize::Zeroizing::new(issued.take_secret().unwrap());
    drop(client);

    let mut client = fixture.connect().await;
    client
        .send(&ClientMessage::Auth(AuthRequest::device_token(
            hello("smoke"),
            Some(fixture.workspace.clone()),
            &credential,
            &secret,
        )))
        .await
        .unwrap();
    assert!(matches!(
        receive(&mut client).await,
        ServerMessage::Accepted(_)
    ));
    assert!(matches!(
        request(
            &mut client,
            1,
            RequestBody::WorkspaceList(WorkspaceListRequest {})
        )
        .await,
        ResponseBody::WorkspaceList(_)
    ));
}

/// 購読中の QUIC 接続がアイドル中でも切断されないことを検証する。
///
/// idle を最小値にしても、event 購読中の QUIC は transport に監視を任せるため、
/// 無通信 7 秒後の request が成功する。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn subscribed_quic_connection_survives_the_idle_timeout() {
    let limits = RemoteLimits::new(
        MaxFrameSize::default(),
        MaxMessageSize::default(),
        AuthenticationTimeout::default(),
        MaxConcurrentRequests::default(),
        IdleTimeout::new(IdleTimeout::MIN).unwrap(),
        RequestTimeout::default(),
        AuthenticationRateLimit::default(),
    )
    .unwrap();
    let fixture = Fixture::with_limits(limits).await;
    let (mut client, _) = fixture.pair("idle-subscriber").await;
    connect_workspace(&mut client, &fixture.workspace).await;
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(matches!(
        request(
            &mut client,
            2,
            RequestBody::WorkspaceList(WorkspaceListRequest {}),
        )
        .await,
        ResponseBody::WorkspaceList(_)
    ));
}
