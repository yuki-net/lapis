use super::*;
use crate::{
    AuthConfig, AuthPolicy, AuthenticationRateLimit, AuthenticationTimeout, CredentialLifetime,
    IdleTimeout, MaxConcurrentRequests, MaxFrameSize, MaxMessageSize, PairingLifetime, RemoteAuth,
    RemoteResponseFuture, RequestTimeout, SessionGrant,
};

struct NoRequests;
impl RemoteRequestHandler for NoRequests {
    fn handle(
        &self,
        _: SessionGrant,
        _: protocol_wire::RequestEnvelope,
    ) -> RemoteResponseFuture<'_> {
        Box::pin(async { panic!("invalid frames must not reach the runtime") })
    }
}

/// Client の transport が Server と同じ idle timeout を使い、その内側で
/// keep-alive を送ることを検証する。quinn の既定 30 秒へ戻ると購読が切れる。
#[test]
fn client_transport_uses_limits_idle_timeout_and_keepalive() {
    let cases = [
        RemoteLimits::default(),
        RemoteLimits::new(
            MaxFrameSize::default(),
            MaxMessageSize::default(),
            AuthenticationTimeout::default(),
            MaxConcurrentRequests::default(),
            IdleTimeout::new(IdleTimeout::MIN).unwrap(),
            RequestTimeout::default(),
            AuthenticationRateLimit::default(),
        )
        .unwrap(),
    ];
    for limits in cases {
        let idle = limits.idle_timeout().duration();
        let config = client_idle_config(limits).unwrap();
        assert_eq!(
            config.idle,
            idle.try_into().unwrap(),
            "client idle timeout must match the limits"
        );
        assert!(!config.keepalive.is_zero(), "keep-alive must be non-zero");
        assert!(
            config.keepalive < idle,
            "keep-alive ({:?}) must stay below the idle timeout ({idle:?})",
            config.keepalive
        );
        assert!(client_transport_config(limits).is_ok());
    }
}

#[test]
fn disabled_quic_cannot_listen_and_invalid_frames_never_dispatch() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let auth = Arc::new(std::sync::Mutex::new(RemoteAuth::system(
                AuthConfig::new(
                    PairingLifetime::new(10).unwrap(),
                    CredentialLifetime::new(20).unwrap(),
                ),
                AuthPolicy::new(Default::default()),
            )));
            let certified =
                rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
            let cert = certified.cert.der().clone();
            let tls = crate::tls13_server_config(
                vec![cert.clone()],
                rustls::pki_types::PrivateKeyDer::Pkcs8(
                    certified.signing_key.serialize_der().into(),
                ),
            )
            .unwrap();
            assert!(
                QuicServer::bind(
                    "127.0.0.1:0".parse().unwrap(),
                    tls.clone(),
                    auth.clone(),
                    Arc::new(NoRequests),
                    RemoteLimits::default()
                )
                .await
                .is_err()
            );
            auth.lock().unwrap().enable();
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
            let mut invalid_utf8 =
                QuicClient::connect(address, "localhost", cert.clone(), RemoteLimits::default())
                    .await
                    .unwrap();
            invalid_utf8.writer.send(vec![0xff].into()).await.unwrap();
            assert!(
                timeout(Duration::from_secs(2), invalid_utf8.recv())
                    .await
                    .unwrap()
                    .is_err()
            );
            let mut oversized =
                QuicClient::connect(address, "localhost", cert, RemoteLimits::default())
                    .await
                    .unwrap();
            // 宣言長だけで拒否し、payloadの受信や大容量確保を待たない。
            let length =
                (RemoteLimits::default().max_message_size().bytes() as u32 + 1).to_be_bytes();
            oversized.writer.get_mut().write_all(&length).await.unwrap();
            assert!(
                timeout(Duration::from_secs(2), oversized.recv())
                    .await
                    .unwrap()
                    .is_err()
            );
            server.shutdown().await;
        });
}

/// WebTransport の ALPN を受ける endpoint でも、Desktop の QUIC 経路が壊れないことを検証する。
///
/// ブラウザー経路は Chrome 157 で実際に接続し、`auth.required` の応答まで確認済み。
/// ここでは同じ endpoint が両方の ALPN を提示したまま、既存の QUIC 経路を保つことを見る。
#[test]
fn webtransport_capable_endpoint_keeps_the_desktop_quic_path() {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let auth = Arc::new(std::sync::Mutex::new(RemoteAuth::system(
                AuthConfig::new(
                    PairingLifetime::new(10).unwrap(),
                    CredentialLifetime::new(20).unwrap(),
                ),
                AuthPolicy::new(Default::default()),
            )));
            auth.lock().unwrap().enable();
            let certified =
                rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
            let cert = certified.cert.der().clone();
            let tls = crate::tls13_server_config(
                vec![cert.clone()],
                rustls::pki_types::PrivateKeyDer::Pkcs8(
                    certified.signing_key.serialize_der().into(),
                ),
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

            let mut client =
                QuicClient::connect(address, "localhost", cert, RemoteLimits::default())
                    .await
                    .unwrap();
            let message = ClientMessage::Request(protocol_wire::RequestEnvelope {
                request_id: protocol_wire::RequestId::try_new("unauthenticated").unwrap(),
                body: protocol_wire::RequestBody::WorkspaceList(Default::default()),
            });
            client.send(&message).await.unwrap();
            let reply = timeout(Duration::from_secs(10), client.recv())
                .await
                .unwrap()
                .unwrap();
            match reply {
                ServerMessage::Error(ref error) => {
                    assert_eq!(error.code.as_str(), protocol_wire::UNAUTHORIZED);
                }
                _ => panic!("unauthenticated request must be rejected"),
            }
            server.shutdown().await;
        });
}
