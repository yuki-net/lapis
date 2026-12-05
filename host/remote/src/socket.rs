use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};

type Frames = LengthDelimitedCodec;

/// イベントの送信待ち上限。超えたら接続を切り、snapshot 復帰へ委ねる。
pub(crate) const BULK_QUEUE_CAPACITY: usize = 64;

/// WebSocket メッセージをバイト列として読む stream。frame の組み立ては codec に任せる。
pub(crate) type WireStream =
    std::pin::Pin<Box<dyn futures_util::Stream<Item = std::io::Result<bytes::Bytes>> + Send>>;

/// Client へ送るフレーム。
pub(crate) enum Outgoing {
    Text(String),
    Close,
}

/// WebSocket の制御路（要求への応答・close）へ積むフレーム。
pub(crate) enum ControlFrame {
    Frame(bytes::Bytes),
    /// close の書き込み完了を受け取る。書き残したまま task を止めないために使う。
    Close(tokio::sync::oneshot::Sender<()>),
}

/// WebSocket の送信路。制御とイベントを別 queue に分け、制御を先に書く。
pub(crate) struct WebSocketWriter {
    control: mpsc::Sender<ControlFrame>,
    bulk: mpsc::Sender<bytes::Bytes>,
    /// 送信 task。Session の終了と一緒に止める。
    task: tokio::task::JoinHandle<()>,
}

impl WebSocketWriter {
    pub(crate) fn new(
        control: mpsc::Sender<ControlFrame>,
        bulk: mpsc::Sender<bytes::Bytes>,
        task: tokio::task::JoinHandle<()>,
    ) -> Self {
        Self {
            control,
            bulk,
            task,
        }
    }

    /// 制御フレームを積む。queue が full でも待つ。イベントの後ろに並ばない。
    pub(crate) async fn send(&self, frame: ControlFrame) -> Result<(), ()> {
        self.control.send(frame).await.map_err(|_| ())
    }

    /// イベントを積む。待たず、詰まったら `Err` で呼び出し側に切断を促す。
    pub(crate) fn try_send_bulk(&self, frame: bytes::Bytes) -> Result<(), ()> {
        self.bulk.try_send(frame).map_err(|_| ())
    }
}

impl Drop for WebSocketWriter {
    fn drop(&mut self) {
        // peer が受信を止めると書き込みは完了しない。Session の終了で socket ごと解放する。
        self.task.abort();
    }
}

/// Client の接続経路。Session 処理はすべて同じで、読み書きの primitive だけが異なる。
///
/// Desktop の QUIC は制御 stream とイベント用 stream を分ける。WebSocket は
/// 単一の TCP 接続へ両方を流し、優先度 queue で応答の詰まりを防ぐ。
pub(crate) enum RemoteSocket {
    Quic {
        connection: quinn::Connection,
        reader: Box<FramedRead<quinn::RecvStream, Frames>>,
        writer: Box<FramedWrite<quinn::SendStream, Frames>>,
        /// イベント stream は専用 task が書く。制御 loop は書き込み完了を待たない。
        bulk: mpsc::Sender<bytes::Bytes>,
    },
    WebSocket {
        reader: Box<FramedRead<tokio_util::io::StreamReader<WireStream, bytes::Bytes>, Frames>>,
        writer: WebSocketWriter,
    },
}

impl RemoteSocket {
    /// 次の JSON text frame。接続終了と不正な UTF-8 は `None`。
    pub(crate) async fn recv(&mut self) -> Option<Result<String, ()>> {
        let frame = match self {
            Self::Quic { reader, .. } => reader.next().await,
            Self::WebSocket { reader, .. } => reader.next().await,
        };
        frame.map(|result| result.map_err(|_| ()).and_then(text))
    }

    pub(crate) async fn send(&mut self, message: Outgoing) -> Result<(), ()> {
        match self {
            Self::Quic {
                connection, writer, ..
            } => match message {
                Outgoing::Text(text) => writer.send(text.into_bytes().into()).await.map_err(|_| ()),
                Outgoing::Close => {
                    writer.close().await.map_err(|_| ())?;
                    // エラー応答をACKされる前にcloseすると、QUICは未送信データを破棄する。
                    writer.get_mut().stopped().await.map_err(|_| ())?;
                    connection.close(0u32.into(), b"session closed");
                    Ok(())
                }
            },
            Self::WebSocket { writer, .. } => match message {
                Outgoing::Text(text) => {
                    writer
                        .send(ControlFrame::Frame(frame(text.as_bytes())))
                        .await
                }
                Outgoing::Close => {
                    // 送信済みの応答が失われないよう、close を書き終えてから task を止める。
                    let (acknowledge, written) = tokio::sync::oneshot::channel();
                    writer.send(ControlFrame::Close(acknowledge)).await?;
                    written.await.map_err(|_| ())
                }
            },
        }
    }

    /// イベントをイベント路へ送る。制御路の応答を待たせない。
    ///
    /// QUIC は専用 writer task の queue へ積む。WebSocket は分割して書く専用 task の
    /// queue へ積む。queue が詰まったら `Err` を返し、呼び出し側が接続を切って
    /// snapshot 復帰へ移す。
    pub(crate) fn send_bulk(&mut self, message: &crate::ServerMessage) -> Result<(), ()> {
        let json = serde_json::to_string(message).map_err(|_| ())?;
        match self {
            Self::Quic { bulk, .. } => bulk.try_send(json.into_bytes().into()).map_err(|_| ()),
            Self::WebSocket { writer, .. } => writer.try_send_bulk(frame(json.as_bytes())),
        }
    }

    /// transport 層が idle を判定するか。QUIC は endpoint の idle timeout を持つ。
    pub(crate) fn manages_idle(&self) -> bool {
        matches!(self, Self::Quic { .. })
    }
}

/// QUIC の codec と同じ「4 byte big-endian 長 + payload」を組み立てる。
///
/// WebSocket はメッセージ境界を持つが、1 つの frame を分割して送るため、
/// どちらの経路でも同じ frame 形式にする。
fn frame(bytes: &[u8]) -> bytes::Bytes {
    let mut frame = bytes::BytesMut::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    frame.freeze()
}

fn text(bytes: bytes::BytesMut) -> Result<String, ()> {
    String::from_utf8(bytes.to_vec()).map_err(|_| ())
}

/// QUIC のイベント stream を専用 task で書き続ける。
///
/// 戻り値の sender が drop されるか writer が失敗すると task は終了する。
pub(crate) fn bulk_writer(
    writer: FramedWrite<quinn::SendStream, Frames>,
) -> mpsc::Sender<bytes::Bytes> {
    let (sender, mut receiver) = mpsc::channel::<bytes::Bytes>(BULK_QUEUE_CAPACITY);
    tokio::spawn(async move {
        let mut writer = writer;
        while let Some(frame) = receiver.recv().await {
            if writer.send(frame).await.is_err() {
                break;
            }
        }
    });
    sender
}

impl Drop for RemoteSocket {
    fn drop(&mut self) {
        if let Self::Quic { connection, .. } = self {
            connection.close(0u32.into(), b"session closed");
        }
    }
}
