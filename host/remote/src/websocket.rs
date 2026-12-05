//! ブラウザーからの WebSocket 直受け。
//!
//! QUIC と同じ Session 処理へ合流させるため、ここでは TCP + WebSocket の読み書きだけを
//! `RemoteSocket::WebSocket` に包む。単一の TCP でイベントが要求応答を詰まらせないよう、
//! 送信は制御とイベントの 2 本の queue に分け、分割した frame の区切りごとに制御を優先する。
//!
//! Host は `wss://` の TLS 終端を持たない。暗号化が必要な場合は前段の reverse proxy で
//! 終端する。

use std::{io, net::SocketAddr, sync::Arc, time::Duration};

use bytes::Bytes;
use futures_util::{Sink, SinkExt, StreamExt, stream::SplitStream};
use protocol_wire::{WEB_SOCKET_KIND_CONTINUATION, WEB_SOCKET_KIND_WHOLE};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::{JoinHandle, JoinSet},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{self, Message, protocol::WebSocketConfig},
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
/// Client から Host へは frame を分割しないため、kind の byte は付かない。wire は
/// binary メッセージだけを使う。Ping / Pong は transport の制御なので読み飛ばし、
/// text と close は frame の並びを保てないため復号の失敗として扱う。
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
fn spawn_writer<S>(mut sink: S) -> WebSocketWriter
where
    S: Sink<Message, Error = tungstenite::Error> + Unpin + Send + 'static,
{
    let (control, mut pending_control) = mpsc::channel::<ControlFrame>(CONTROL_QUEUE_CAPACITY);
    let (bulk, mut pending_bulk) = mpsc::channel::<Bytes>(BULK_QUEUE_CAPACITY);
    let task = tokio::spawn(async move {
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
                // 制御フレームは分割しない。応答より優先度の高いものは無い。
                Step::Control(ControlFrame::Frame(frame)) => {
                    if sink.send(whole_message(&frame)).await.is_err() {
                        return;
                    }
                }
                Step::Control(ControlFrame::Close(acknowledge)) => {
                    let _ = sink.send(Message::Close(None)).await;
                    let _ = sink.close().await;
                    let _ = acknowledge.send(());
                    return;
                }
                // 接続 loop が終了した。書き残しより Session の終了を優先する。
                Step::ControlClosed => return,
                Step::Chunk => {
                    let Some((kind, chunk)) = frame.as_mut().and_then(ChunkedFrame::next) else {
                        frame = None;
                        continue;
                    };
                    if sink
                        .send(Message::Binary(message(kind, &chunk)))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    });
    WebSocketWriter::new(control, bulk, task)
}

enum Step {
    Control(ControlFrame),
    Chunk,
    ControlClosed,
}

fn whole_message(frame: &[u8]) -> Message {
    Message::Binary(message(WEB_SOCKET_KIND_WHOLE, frame))
}

/// kind を前置した WebSocket メッセージを組み立てる。
fn message(kind: u8, payload: &[u8]) -> Bytes {
    let mut buffer = bytes::BytesMut::with_capacity(1 + payload.len());
    buffer.extend_from_slice(&[kind]);
    buffer.extend_from_slice(payload);
    buffer.freeze()
}

/// 分割して書く 1 frame。断片は元の frame を共有する。
struct ChunkedFrame {
    frame: Bytes,
    offset: usize,
    /// 分割するか。1 メッセージに収まる frame は分割しない。
    split: bool,
}

impl ChunkedFrame {
    fn new(frame: Bytes) -> Self {
        Self {
            split: frame.len() > WRITE_CHUNK_BYTES,
            frame,
            offset: 0,
        }
    }

    fn next(&mut self) -> Option<(u8, Bytes)> {
        if self.offset >= self.frame.len() {
            return None;
        }
        let end = (self.offset + WRITE_CHUNK_BYTES).min(self.frame.len());
        let chunk = self.frame.slice(self.offset..end);
        self.offset = end;
        let kind = if self.split {
            WEB_SOCKET_KIND_CONTINUATION
        } else {
            WEB_SOCKET_KIND_WHOLE
        };
        Some((kind, chunk))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, sync::Mutex};

    /// 書かれたメッセージを記録する sink と、その記録先。
    type RecordingSink = std::pin::Pin<Box<dyn Sink<Message, Error = tungstenite::Error> + Send>>;

    /// 書かれたメッセージを順に記録する sink。
    ///
    /// 実際の TCP と同じく書き込みのたびに他 task へ譲る。譲らずに書けると、
    /// 送信 task が 1 回の poll で frame を書き切ってしまい、優先度の検証にならない。
    fn recording_sink() -> (RecordingSink, Arc<Mutex<Vec<Message>>>) {
        let written = Arc::new(Mutex::new(Vec::new()));
        let sink = futures_util::sink::unfold(written.clone(), |written, message| async move {
            tokio::task::yield_now().await;
            written.lock().unwrap().push(message);
            Ok::<_, tungstenite::Error>(written)
        });
        let sink: RecordingSink = Box::pin(sink);
        (sink, written)
    }

    fn kinds(written: &[Message]) -> Vec<u8> {
        written
            .iter()
            .filter_map(|message| match message {
                Message::Binary(bytes) => bytes.first().copied(),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn control_preempts_a_split_frame_before_its_last_chunk() {
        const CHUNKS: usize = 64;
        let (sink, written) = recording_sink();
        let writer = spawn_writer(sink);
        let frame = Bytes::from(vec![7_u8; WRITE_CHUNK_BYTES * CHUNKS]);
        writer.try_send_bulk(frame.clone()).unwrap();
        // 最初の断片が書かれてから制御を積む。
        while written.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
        writer
            .send(ControlFrame::Frame(Bytes::from_static(b"reply")))
            .await
            .unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while written.lock().unwrap().len() < CHUNKS + 1 && tokio::time::Instant::now() < deadline {
            tokio::task::yield_now().await;
        }
        let written = written.lock().unwrap();
        let kinds = kinds(&written);
        assert_eq!(kinds.len(), CHUNKS + 1);
        // 制御応答は frame の最後の断片より前に書かれる。
        let reply = kinds
            .iter()
            .position(|kind| *kind == WEB_SOCKET_KIND_WHOLE)
            .expect("reply must be written");
        assert!(reply > 0 && reply < kinds.len() - 1);
        // 制御応答は分割中の断片に混ざらず、独立したメッセージとして書かれる。
        let Message::Binary(bytes) = &written[reply] else {
            panic!("reply must be binary")
        };
        assert_eq!(&bytes[1..], b"reply");
        // 断片を繋ぐと元の frame に戻る。
        let mut assembled = Vec::new();
        for message in written.iter() {
            let Message::Binary(bytes) = message else {
                panic!("frames must be binary")
            };
            if bytes[0] == WEB_SOCKET_KIND_CONTINUATION {
                assembled.extend_from_slice(&bytes[1..]);
            }
        }
        assert_eq!(assembled, frame);
    }

    #[tokio::test]
    async fn a_frame_that_fits_one_message_is_not_split() {
        let (sink, written) = recording_sink();
        let writer = spawn_writer(sink);
        writer.try_send_bulk(Bytes::from_static(b"small")).unwrap();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while written.lock().unwrap().is_empty() && tokio::time::Instant::now() < deadline {
            tokio::task::yield_now().await;
        }
        let written = written.lock().unwrap();
        assert_eq!(kinds(&written), vec![WEB_SOCKET_KIND_WHOLE]);
    }

    #[test]
    fn a_frame_is_split_at_the_write_chunk_boundary() {
        let frame = Bytes::from(vec![7_u8; WRITE_CHUNK_BYTES * 2 + 10]);
        let mut chunked = ChunkedFrame::new(frame.clone());
        let mut seen = Vec::new();
        while let Some((kind, chunk)) = chunked.next() {
            assert_eq!(kind, WEB_SOCKET_KIND_CONTINUATION);
            assert!(!chunk.is_empty());
            assert!(chunk.len() <= WRITE_CHUNK_BYTES);
            seen.extend_from_slice(&chunk);
        }
        assert_eq!(seen, frame);
        assert!(chunked.next().is_none());
    }

    #[test]
    fn a_small_frame_is_written_whole() {
        let frame = Bytes::from_static(b"small");
        let mut chunked = ChunkedFrame::new(frame.clone());
        assert_eq!(chunked.next(), Some((WEB_SOCKET_KIND_WHOLE, frame)));
        assert!(chunked.next().is_none());
    }
}
