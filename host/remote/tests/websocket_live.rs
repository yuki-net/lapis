//! WebSocket 経路の実接続検証。
//!
//! Host の WebSocket listener へ実際に TCP で接続し、認証・要求応答・イベント購読が
//! QUIC と同じ Session 処理で成立することを確認する。Host から来る frame は先頭 1 byte の
//! kind の後に 4 byte big-endian 長 + UTF-8 JSON で、kind が CONTINUATION の間は 1 つの
//! WebSocket メッセージが frame の一部になる。Client から Host へは分割しない。

#[path = "common/mod.rs"]
mod common;

use std::{net::SocketAddr, time::Duration};

use common::*;
use futures_util::{SinkExt, StreamExt};
use host_remote::*;
use protocol_wire::*;
use tokio_tungstenite::tungstenite::Message;

const TIMEOUT: Duration = Duration::from_secs(10);

/// length-delimited frame を WebSocket メッセージの列として扱う Client。
struct WebSocketClient {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    buffer: Vec<u8>,
}

impl WebSocketClient {
    async fn connect(address: SocketAddr) -> Self {
        // ブラウザーと同じ組み立てで接続先を作る。
        let url = WebEndpoint::from_host(&address.to_string()).unwrap().url;
        let (socket, _) = tokio::time::timeout(TIMEOUT, tokio_tungstenite::connect_async(url))
            .await
            .unwrap()
            .unwrap();
        Self {
            socket,
            buffer: Vec::new(),
        }
    }

    /// 1 つの frame を `split` 個の WebSocket メッセージへ分けて送る。
    async fn send_split(&mut self, message: &ClientMessage, split: usize) {
        let body = serde_json::to_vec(message).unwrap();
        let mut frame = Vec::with_capacity(4 + body.len());
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frame.extend_from_slice(&body);
        let chunk = frame.len().div_ceil(split).max(1);
        let pieces = frame.chunks(chunk).map(<[u8]>::to_vec).collect::<Vec<_>>();
        for piece in pieces {
            self.socket
                .send(Message::Binary(piece.into()))
                .await
                .unwrap();
        }
    }

    /// 受信メッセージの kind を見て frame を組み立てる。ブラウザー側と同じ手順。
    async fn recv(&mut self) -> ServerMessage {
        loop {
            if let Some(frame) = take_frame(&mut self.buffer) {
                return serde_json::from_slice(&frame).unwrap();
            }
            let message = tokio::time::timeout(TIMEOUT, self.socket.next())
                .await
                .expect("websocket message")
                .expect("websocket open")
                .expect("websocket frame");
            if let Message::Close(_) = message {
                panic!("websocket closed before a complete frame")
            }
            let Message::Binary(bytes) = message else {
                continue;
            };
            let (kind, payload) = bytes.split_first().expect("kind byte");
            match *kind {
                WEB_SOCKET_KIND_WHOLE => {
                    // 分割中の frame に割り込んだら、通り過ぎて組み立てを壊さない。
                    assert!(self.buffer.is_empty(), "whole frame while splitting");
                    self.buffer.extend_from_slice(payload);
                }
                WEB_SOCKET_KIND_CONTINUATION => self.buffer.extend_from_slice(payload),
                kind => panic!("unexpected kind {kind}"),
            }
        }
    }
}

fn take_frame(buffer: &mut Vec<u8>) -> Option<Vec<u8>> {
    if buffer.len() < 4 {
        return None;
    }
    let length = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
    if buffer.len() < 4 + length {
        return None;
    }
    let frame = buffer[4..4 + length].to_vec();
    buffer.drain(..4 + length);
    Some(frame)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn websocket_pairing_and_requests_share_the_quic_session_processing() {
    let live = live_setup();
    let server = WebSocketServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        live.auth.clone(),
        live.handler.clone(),
        RemoteLimits::default(),
    )
    .await
    .unwrap();
    let address = server.listening_address();
    let mut client = WebSocketClient::connect(address).await;

    client
        .send_split(&ClientMessage::Hello(hello("web-client")), 1)
        .await;
    assert!(matches!(
        client.recv().await,
        ServerMessage::AuthRequired(_)
    ));

    let token = live
        .auth
        .lock()
        .unwrap()
        .begin_pairing(live.workspace.clone())
        .unwrap();
    // frame を複数の WebSocket メッセージへ分割して送っても組み立てられる。
    client
        .send_split(
            &ClientMessage::Pair(PairRequest::new(hello("web-client"), token.secret_bytes())),
            3,
        )
        .await;
    let ServerMessage::Paired(paired) = client.recv().await else {
        panic!("pairing failed");
    };
    assert_eq!(paired.hello.workspace_id, Some(live.workspace.clone()));

    client
        .send_split(
            &ClientMessage::Request(RequestEnvelope {
                request_id: RequestId::try_new("request-1").unwrap(),
                body: RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                    workspace_id: live.workspace.clone(),
                }),
            }),
            1,
        )
        .await;
    assert!(matches!(
        client.recv().await,
        ServerMessage::Response(ResponseEnvelope {
            body: ResponseBody::WorkspaceConnect(_),
            ..
        })
    ));

    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn websocket_closes_when_authentication_times_out() {
    let live = live_setup();
    let limits = RemoteLimits::new(
        MaxFrameSize::new(MaxFrameSize::MIN_BYTES).unwrap(),
        MaxMessageSize::new(MaxMessageSize::MIN_BYTES).unwrap(),
        AuthenticationTimeout::new(AuthenticationTimeout::MIN).unwrap(),
        MaxConcurrentRequests::new(MaxConcurrentRequests::MIN).unwrap(),
        IdleTimeout::new(IdleTimeout::MIN).unwrap(),
        RequestTimeout::new(RequestTimeout::MIN).unwrap(),
        RemoteLimits::default().authentication_rate_limit(),
    )
    .unwrap();
    let server = WebSocketServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        live.auth.clone(),
        live.handler.clone(),
        limits,
    )
    .await
    .unwrap();
    let mut client = WebSocketClient::connect(server.listening_address()).await;
    // WebSocket は transport が idle を判定しないため、Session 側の timeout で閉じる。
    assert!(matches!(client.recv().await, ServerMessage::Error(_)));
    server.shutdown().await;
}
