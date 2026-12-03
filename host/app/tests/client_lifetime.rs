use host_app::{BackendClient, BackendHost};
use host_remote::*;
use protocol_wire::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// `subscribe_workspace` が購読用の一時 Client を保持し、Session を切断しないことを確かめる。
///
/// Client を Drop すると Embedded では Session が切断され、返した receiver が最初から
/// 切断済みになる。fixture 無しで走るので、git 拡張の有無に関係なく退行を捕まえる。
#[test]
fn subscribe_workspace_keeps_the_session_alive() {
    let root = tempfile::tempdir().unwrap();
    let host = BackendHost::start().unwrap();
    let client: BackendClient = host.clone().into();
    let (_, workspace) = client.workspace_for_directory(root.path()).unwrap();
    let events = client.subscribe_workspace(workspace).unwrap();
    match events.recv_timeout(Duration::from_millis(200)) {
        // イベントが来ても来なくてもよい。切断されていないことだけを確かめる。
        Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("購読が Session の切断で失われています")
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn short_lived_clients_release_connections_and_feature_ports_keep_working() {
    let root = tempfile::tempdir().unwrap();
    let host = BackendHost::start().unwrap();
    let workspace = host.register_workspace(root.path()).unwrap();
    let auth = Arc::new(Mutex::new(RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(300).unwrap(),
            CredentialLifetime::new(3600).unwrap(),
        ),
        AuthPolicy::new(host_app::supported_capabilities()),
    )));
    auth.lock().unwrap().enable();
    let token = auth
        .lock()
        .unwrap()
        .begin_pairing(workspace.clone())
        .unwrap();
    let certified = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let certificate = certified.cert.der().clone();
    let tls = tls13_server_config(
        vec![certificate.clone()],
        rustls::pki_types::PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into()),
    )
    .unwrap();
    let server = QuicServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        tls,
        auth,
        Arc::new(BackendRemoteHandler::new(host.service())),
        RemoteLimits::default(),
    )
    .await
    .unwrap();
    let config = QuicConnectionConfig::pair(
        server.listening_address().unwrap(),
        "localhost".to_owned(),
        certificate,
        HelloRequest {
            protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
            client_id: ClientId::try_new("lifetime-test").unwrap(),
            client_name: "test".to_owned(),
            client_kind: ClientKind::Desktop,
            requested_capabilities: host_app::supported_capabilities(),
        },
        Some(workspace.clone()),
        token.secret_bytes(),
    )
    .await
    .unwrap();
    tokio::task::spawn_blocking(move || {
        let _client = BackendClient::remote(
            std::env::temp_dir().join("snowfairy-lifetime-virtual"),
            config.clone(),
        )
        .unwrap();
        for _ in 0..160 {
            let connection = QuicConnection::connect(config.clone()).unwrap();
            assert!(matches!(
                connection
                    .request(RequestBody::FileTree(FileTreeRequest {
                        workspace_id: workspace.clone(),
                        path: None,
                    }))
                    .unwrap(),
                ResponseBody::FileTree(_)
            ));
            drop(connection);
        }
    })
    .await
    .unwrap();
    server.shutdown().await;
}
