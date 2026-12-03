//! ブラウザーからの WebSocket 直受け。
//!
//! QUIC と同じ Session 処理へ合流させるため、ここでは TCP + WebSocket の読み書きだけを
//! `RemoteSocket::WebSocket` に包む。単一の TCP でイベントが要求応答を詰まらせないよう、
//! 送信は制御とイベントの 2 本の queue に分け、大きな frame は区切りごとに制御を優先する。
//!
//! Host は `wss://` の TLS 終端を持たない。暗号化が必要な場合は前段の reverse proxy で
//! 終端する。

use std::{io, net::SocketAddr, sync::Arc, time::Duration};

use bytes::Bytes;
use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::{JoinHandle, JoinSet},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::WebSocketConfig},
};

use crate::{
    RemoteLimits, RemoteRequestHandler, SharedRemoteAuth,
    connection::{EndpointState, MAX_CONNECTIONS, codec, handle_socket},
    socket::{BULK_QUEUE_CAPACITY, ControlFrame, RemoteSocket, WebSocketWriter, WireStream},
};

/// 制御路（要求への応答と close）の送信待ち上限。応答は待たせない。
const CONTROL_QUEUE_CAPACITY: usize = 8;

/// 1 回の WebSocket メッセージで送る frame の断片。
///
/// 大きな frame をこの単位で区切り、区切りごとに制御路を先に掃く。16 KiB なら
/// 100 Mbps の経路でも応答が割り込むまで 1.3 ms 程度で、frame 上限（16 MiB）の
/// 1/1000 にあたる。これより小さくすると WebSocket のヘッダー比率が上がる。
const WRITE_CHUNK_BYTES: usize = 16 * 1024;

/// WebSocket のハンドシェイクを待つ上限。
const SETUP_TIMEOUT: Duration = Duration::from_secs(10);

type Sink = SplitSink<WebSocketStream<TcpStream>, Message>;

/// TCP で待ち受け、WebSocket の upgrade を Session へ引き渡す。
pub struct WebSocketServer {
    listening_address: SocketAddr,
    task: Option<JoinHandle<()>>,
}

impl WebSocketServer {
    /// UDP の QUIC と同じ `ip:port` を TCP で待ち受ける。
    ///
    /// Client は `ws://<host>:<port>/snowfairy` へ接続する。port 0 を渡した場合は
    /// 呼び出し側が QUIC の確定後のアドレスを渡す前提で、ここでは自動割当しない。
    pub async fn bind(
        address: SocketAddr,
        auth: SharedRemoteAuth,
        handler: Arc<dyn RemoteRequestHandler>,
        limits: RemoteLimits,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        if !auth
            .lock()
            .map_err(|_| "authentication state unavailable")?
            .is_enabled()
        {
            return Err("remote access is disabled".into());
        }
        let listener = TcpListener::bind(address).await?;
        let listening_address = listener.local_addr()?;
        let state = EndpointState::new(auth, handler, limits);
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, peer)) = accepted else {
                            // file descriptor の枯渇など、待ち受けを続けられない失敗。
                            eprintln!("WebSocketの待ち受けを終了します");
                            break;
                        };
                        if connections.len() >= MAX_CONNECTIONS
                            || !state
                                .authentication_attempts
                                .allows(peer.ip(), std::time::Instant::now())
                        {
                            continue;
                        }
                        let state = state.clone();
                        connections.spawn(accept_connection(stream, state, peer));
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
            connections.abort_all();
            while connections.join_next().await.is_some() {}
        });
        Ok(Self {
            listening_address,
            task: Some(task),
        })
    }

    pub fn listening_address(&self) -> SocketAddr {
        self.listening_address
    }

    /// 待ち受けを止め、接続中の Session を切断する。
    pub async fn shutdown(mut self) {
        if let Some(task) = self.task.take() {
            // 接続 task は JoinSet ごと drop される。Session の解除は接続側の guard が行う。
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for WebSocketServer {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn accept_connection(stream: TcpStream, state: EndpointState, peer: SocketAddr) {
    // 小さな応答を Nagle で待たせない。
    let _ = stream.set_nodelay(true);
    let message_limit = state.limits.max_message_size().bytes();
    let config = WebSocketConfig::default()
        .max_message_size(Some(message_limit))
        .max_frame_size(Some(message_limit));
    let socket = match tokio::time::timeout(
        SETUP_TIMEOUT,
        tokio_tungstenite::accept_async_with_config(stream, Some(config)),
    )
    .await
    {
        Ok(Ok(socket)) => socket,
        // upgrade に失敗した接続は認証材料を受け取っていない。認証失敗としては数えない。
        Ok(Err(_)) | Err(_) => return,
    };
    let (sink, stream) = socket.split();
    let reader =
        codec(state.limits).new_read(tokio_util::io::StreamReader::new(wire_stream(stream)));
    handle_socket(
        RemoteSocket::WebSocket {
            reader: Box::new(reader),
            writer: spawn_writer(sink),
        },
        state,
        peer,
    )
    .await;
}

/// WebSocket のメッセージを、frame の組み立て前のバイト列として流す。
///
/// wire は binary メッセージだけを使う。Ping / Pong は transport の制御なので
/// 読み飛ばし、text と close は frame の並びを保てないため復号の失敗として扱う。
fn wire_stream(stream: SplitStream<WebSocketStream<TcpStream>>) -> WireStream {
    Box::pin(stream.filter_map(|message| async move {
        match message {
            Ok(Message::Binary(bytes)) => Some(Ok(bytes)),
            Ok(Message::Ping(_) | Message::Pong(_)) => None,
            Ok(_) => Some(Err(io::Error::other("websocket message is not binary"))),
            Err(error) => Some(Err(io::Error::other(error))),
        }
    }))
}

/// 制御を優先する送信 task を起動する。
fn spawn_writer(mut sink: Sink) -> WebSocketWriter {
    let (control, mut pending_control) = mpsc::channel::<ControlFrame>(CONTROL_QUEUE_CAPACITY);
    let (bulk, mut pending_bulk) = mpsc::channel::<Bytes>(BULK_QUEUE_CAPACITY);
    tokio::spawn(async move {
        // 分割送信中の frame。残りを chunk 単位で書き進める。
        let mut frame: Option<ChunkedFrame> = None;
        let mut bulk_open = true;
        loop {
            let step = tokio::select! {
                biased;
                // 制御路は常に先。イベントの書き込み中でも区切りで割り込む。
                message = pending_control.recv() => match message {
                    Some(message) => Step::Control(message),
                    None => Step::ControlClosed,
                },
                _ = std::future::ready(()), if frame.is_some() => Step::Chunk,
                message = pending_bulk.recv(), if bulk_open => match message {
                    Some(message) => {
                        frame = Some(ChunkedFrame::new(message));
                        Step::Chunk
                    }
                    None => {
                        bulk_open = false;
                        Step::Chunk
                    }
                },
            };
            match step {
                Step::Control(ControlFrame::Frame(message)) => {
                    if sink.send(Message::Binary(message)).await.is_err() {
                        return;
                    }
                }
                Step::Control(ControlFrame::Close) => {
                    let _ = sink.send(Message::Close(None)).await;
                    let _ = sink.close().await;
                    return;
                }
                // 接続 loop が終了した。書き残しより Session の終了を優先する。
                Step::ControlClosed => return,
                Step::Chunk => {
                    let Some(chunk) = frame.as_mut().and_then(ChunkedFrame::next) else {
                        frame = None;
                        continue;
                    };
                    if sink.send(Message::Binary(chunk)).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    WebSocketWriter::new(control, bulk)
}

enum Step {
    Control(ControlFrame),
    Chunk,
    ControlClosed,
}

/// 分割して書く 1 frame。断片は元の frame を共有する。
struct ChunkedFrame {
    frame: Bytes,
    offset: usize,
}

impl ChunkedFrame {
    fn new(frame: Bytes) -> Self {
        Self { frame, offset: 0 }
    }

    fn next(&mut self) -> Option<Bytes> {
        if self.offset >= self.frame.len() {
            return None;
        }
        let end = (self.offset + WRITE_CHUNK_BYTES).min(self.frame.len());
        let chunk = self.frame.slice(self.offset..end);
        self.offset = end;
        Some(chunk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_split_at_the_write_chunk_boundary() {
        let frame = Bytes::from(vec![7_u8; WRITE_CHUNK_BYTES * 2 + 10]);
        let mut chunked = ChunkedFrame::new(frame.clone());
        let mut seen = Vec::new();
        while let Some(chunk) = chunked.next() {
            assert!(!chunk.is_empty());
            assert!(chunk.len() <= WRITE_CHUNK_BYTES);
            seen.extend_from_slice(&chunk);
        }
        // 断片の並びを戻すと元の frame になる。
        assert_eq!(seen, frame);
        assert!(chunked.next().is_none());
    }

    #[test]
    fn a_small_frame_is_written_whole() {
        let frame = Bytes::from_static(b"small");
        let mut chunked = ChunkedFrame::new(frame.clone());
        assert_eq!(chunked.next(), Some(frame));
        assert!(chunked.next().is_none());
    }
}
