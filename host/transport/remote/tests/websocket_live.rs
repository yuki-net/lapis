//! WebSocket 経路と QUIC 経路が同じ認証済み runtime を共有することの検証。
//!
//! かつて `host/app/tests/quic.rs` の `websocket_and_quic_keep_the_same_authenticated_runtime`。

mod common;

use std::{sync::Arc, time::Duration};

use client_api::*;
use common::{connect_workspace, hello, live_setup, pair, request};
use remote::*;

/// WebSocket と QUIC は同じ認証済み runtime を共有する。
#[test]
fn websocket_and_quic_keep_the_same_authenticated_runtime() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{
        Connector,
        tungstenite::{Message, client::IntoClientRequest},
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let live = live_setup();
        let quic = live.bind_quic().await;
        let ws_server = RemoteServer::start(
            RemoteServerConfig::new(
                "127.0.0.1:0".parse().unwrap(),
                live.tls.clone(),
                RemoteLimits::default(),
            ),
            live.auth.clone(),
            live.handler.clone(),
        )
        .unwrap();

        let mut roots = rustls::RootCertStore::empty();
        roots.add(live.cert.clone()).unwrap();
        let client_tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
        let mut ws_request = format!(
            "wss://localhost:{}{}",
            ws_server.listening_address().port(),
            REMOTE_WEBSOCKET_PATH
        )
        .into_client_request()
        .unwrap();
        ws_request.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            REMOTE_WEBSOCKET_PROTOCOL.parse().unwrap(),
        );
        let (mut socket, _) = tokio_tungstenite::connect_async_tls_with_config(
            ws_request,
            None,
            false,
            Some(Connector::Rustls(Arc::new(client_tls))),
        )
        .await
        .unwrap();

        let token = live
            .auth
            .lock()
            .unwrap()
            .begin_pairing(live.workspace.clone())
            .unwrap();
        socket
            .send(Message::text(
                serde_json::to_string(&ClientMessage::Pair(PairRequest::new(
                    hello("websocket"),
                    token.secret_bytes(),
                )))
                .unwrap(),
            ))
            .await
            .unwrap();
        let paired = socket.next().await.unwrap().unwrap().into_text().unwrap();
        assert!(matches!(
            serde_json::from_str::<ServerMessage>(&paired).unwrap(),
            ServerMessage::Paired(_)
        ));
        socket
            .send(Message::text(
                serde_json::to_string(&ClientMessage::Request(RequestEnvelope {
                    request_id: RequestId::try_new("connect").unwrap(),
                    body: RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                        workspace_id: live.workspace.clone(),
                    }),
                }))
                .unwrap(),
            ))
            .await
            .unwrap();
        let connected = socket.next().await.unwrap().unwrap().into_text().unwrap();
        assert!(matches!(
            serde_json::from_str::<ServerMessage>(&connected).unwrap(),
            ServerMessage::Response(ResponseEnvelope {
                body: ResponseBody::WorkspaceConnect(_),
                ..
            })
        ));

        let quic_address = quic.listening_address().unwrap();
        let (mut quic_client, _) = pair(&live, quic_address, "quic").await;
        connect_workspace(&mut quic_client, &live.workspace).await;
        assert!(matches!(
            request(
                &mut quic_client,
                2,
                RequestBody::DocumentCreate(DocumentCreateRequest {
                    workspace_id: live.workspace.clone(),
                    path: WorkspaceRelativePath::parse("shared.ts").unwrap(),
                    encoding: DocumentEncoding::Utf8,
                    content: "shared".to_owned(),
                }),
            )
            .await,
            ResponseBody::DocumentCreate(_)
        ));

        let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .into_text()
            .unwrap();
        assert!(matches!(
            serde_json::from_str::<ServerMessage>(&message).unwrap(),
            ServerMessage::Event(EventEnvelope {
                body: EventBody::DocumentReplaced { .. },
                ..
            })
        ));

        drop(socket);
        ws_server.shutdown().unwrap();
        quic.shutdown().await;
    });
}
