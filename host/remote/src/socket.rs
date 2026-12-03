use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};

use crate::webtransport::{SessionReader, SessionWriter};

type Frames = LengthDelimitedCodec;

/// 高頻度 stream の送信待ち上限。超えたら接続を切り、snapshot 復帰へ委ねる。
const BULK_QUEUE_CAPACITY: usize = 64;

/// Client へ送るフレーム。
pub(crate) enum Outgoing {
    Text(String),
    Close,
}

/// Client の接続経路。Session 処理はすべて同じで、読み書きの primitive だけが異なる。
///
/// Desktop の QUIC は制御 stream とイベント用 stream を分ける。WebTransport は
/// ブラウザーの単一 stream 制約へ合わせて、同じ writer へ両方を流す。
pub(crate) enum RemoteSocket {
    Quic {
        connection: quinn::Connection,
        reader: Box<FramedRead<quinn::RecvStream, Frames>>,
        writer: Box<FramedWrite<quinn::SendStream, Frames>>,
        /// イベント stream は専用 task が書く。制御 loop は書き込み完了を待たない。
        bulk: mpsc::Sender<bytes::Bytes>,
    },
    /// WebTransport のセッション。終了は CONNECT ストリームの FIN だけで、
    /// 同じ QUIC 接続の他のセッションを閉じない。
    WebTransport {
        reader: Box<FramedRead<SessionReader, Frames>>,
        writer: Box<FramedWrite<SessionWriter, Frames>>,
    },
}

impl RemoteSocket {
    /// 次の JSON text frame。接続終了と不正な UTF-8 は `None`。
    pub(crate) async fn recv(&mut self) -> Option<Result<String, ()>> {
        match self {
            Self::Quic { reader, .. } => reader
                .next()
                .await
                .map(|result| result.map_err(|_| ()).and_then(text)),
            Self::WebTransport { reader, .. } => reader
                .next()
                .await
                .map(|result| result.map_err(|_| ()).and_then(text)),
        }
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
            Self::WebTransport { writer, .. } => match message {
                Outgoing::Text(text) => writer.send(text.into_bytes().into()).await.map_err(|_| ()),
                // 送信済みの応答が失われないよう、FIN で正常に閉じる。
                Outgoing::Close => writer.close().await.map_err(|_| ()),
            },
        }
    }

    /// イベントを専用 stream へ送る。WebTransport は同じ stream を使う。
    ///
    /// Desktop の QUIC は専用 writer task の queue へ積み、制御 loop を待たせない。
    /// queue が詰まったら `Err` を返し、呼び出し側が接続を切って snapshot 復帰へ移す。
    pub(crate) async fn send_bulk(&mut self, message: &crate::ServerMessage) -> Result<(), ()> {
        let json = serde_json::to_string(message).map_err(|_| ())?;
        match self {
            Self::Quic { bulk, .. } => bulk.try_send(json.into_bytes().into()).map_err(|_| ()),
            Self::WebTransport { writer, .. } => {
                writer.send(json.into_bytes().into()).await.map_err(|_| ())
            }
        }
    }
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
