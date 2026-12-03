use super::RequestReply;
use super::*;
use crate::{
    AuthConfig, AuthPolicy, CredentialLifetime, PairingLifetime, QuicServer, RemoteAuth,
    RemoteRequestHandler, RemoteResponseFuture, SessionGrant, tls13_server_config,
};
use rustls::pki_types::PrivateKeyDer;
use std::sync::Mutex;

struct NoRequests;

impl RemoteRequestHandler for NoRequests {
    fn handle(
        &self,
        _: SessionGrant,
        _: protocol_wire::RequestEnvelope,
    ) -> RemoteResponseFuture<'_> {
        Box::pin(async { panic!("authentication must not dispatch requests") })
    }
}

fn hello() -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new("desktop-oidc-test").unwrap(),
        client_name: "Desktop".to_owned(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: Default::default(),
    }
}

#[test]
fn cancelled_async_request_is_detected_before_dispatch() {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let reply = RequestReply::Async(sender);
    assert!(!reply.is_cancelled());
    drop(receiver);
    assert!(reply.is_cancelled());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oidc_connection_authenticates_with_a_stored_id_token() {
    let auth = Arc::new(Mutex::new(RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(10).unwrap(),
            CredentialLifetime::new(20).unwrap(),
        )
        .with_auto_approve_oidc_devices(true),
        AuthPolicy::new(Default::default()),
    )));
    {
        let mut auth = auth.lock().unwrap();
        auth.enable();
        auth.enable_oidc(
            Arc::new(crate::oidc::test_verifier()),
            protocol_wire::OidcClientConfig {
                issuer: "https://idp.example".to_owned(),
                client_id: "lapis".to_owned(),
                scopes: vec!["openid".to_owned()],
            },
        );
    }
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let certificate = certified.cert.der().clone();
    let tls = tls13_server_config(
        vec![certificate.clone()],
        PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into()),
    )
    .unwrap();
    let server = QuicServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        tls,
        auth,
        Arc::new(NoRequests),
        RemoteLimits::default(),
    )
    .await
    .unwrap();
    let address = server.listening_address().unwrap();
    let id_token = crate::oidc::test_token("alice", jsonwebtoken::get_current_timestamp() + 300);
    let config = QuicConnectionConfig::oidc(
        address,
        "localhost".to_owned(),
        certificate,
        hello(),
        Some(WorkspaceId::try_new("workspace-1").unwrap()),
        id_token.clone(),
    );
    assert_eq!(config.id_token(), Some(id_token.as_str()));
    let (client, hello) = config.authenticate().await.unwrap();
    assert_eq!(hello.subject.as_deref(), Some("alice"));
    drop(client);
    server.shutdown().await;
}
