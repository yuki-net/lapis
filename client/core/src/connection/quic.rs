use std::{net::SocketAddr, sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use quinn::crypto::rustls::QuicClientConfig;
use rustls::pki_types::CertificateDer;
use tokio::time::timeout;
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Host が 1 メッセージへ送れる既定の上限（`MaxMessageSize::DEFAULT_BYTES`）と揃える。
const DEFAULT_MAX_MESSAGE_SIZE: usize = 16 * 1024 * 1024;
const DEFAULT_AUTHENTICATION_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Client 側 QUIC transport の上限と timeout。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientLimits {
    /// codec が受け付ける 1 frame の上限。Host が送り得る `max_message_size` に合わせる。
    pub max_message_size: usize,
    pub authentication_timeout: Duration,
    pub idle_timeout: Duration,
    pub request_timeout: Duration,
}

impl Default for ClientLimits {
    fn default() -> Self {
        Self {
            max_message_size: DEFAULT_MAX_MESSAGE_SIZE,
            authentication_timeout: DEFAULT_AUTHENTICATION_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClientIdleConfig {
    idle: quinn::IdleTimeout,
    keepalive: Duration,
}

/// limits から Client の idle timeout と keep-alive 間隔を決める。
///
/// keep-alive は idle の 1/3 を 100ms〜20 秒に収め、最後に idle/2 で頭打ちにする。
/// idle が短い場合でも正の keep-alive が idle を追い越さない。
fn client_idle_config(limits: ClientLimits) -> Result<ClientIdleConfig, Error> {
    // quinn の IdleTimeout はミリ秒未満を切り捨てるため、1ms 未満は明示的に拒否する。
    if limits.idle_timeout < Duration::from_millis(1) {
        return Err("idle timeout must be at least 1ms".into());
    }
    let keepalive = (limits.idle_timeout / 3)
        .clamp(Duration::from_millis(100), Duration::from_secs(20))
        .min(limits.idle_timeout / 2);
    Ok(ClientIdleConfig {
        idle: limits.idle_timeout.try_into()?,
        keepalive,
    })
}

fn client_transport_config(limits: ClientLimits) -> Result<quinn::TransportConfig, Error> {
    let idle = client_idle_config(limits)?;
    let mut transport = quinn::TransportConfig::default();
    transport.max_idle_timeout(Some(idle.idle));
    transport.keep_alive_interval(Some(idle.keepalive));
    Ok(transport)
}

/// 受信 frame の上限は Host 側 codec と同じ `max_message_size` を使う。
///
/// `max_frame_size`（既定 1 MiB）で切ると、Host が 16 MiB まで送れる応答
/// （大きい snapshot など）を Client 側だけが拒否する。
fn codec(limits: ClientLimits) -> tokio_util::codec::length_delimited::Builder {
    let mut builder = LengthDelimitedCodec::builder();
    builder.max_frame_length(limits.max_message_size);
    builder
}

/// 証明書検証を省略しない QUIC 接続。
///
/// Desktop は制御用と高頻度データ用に bidi stream を 2 本開く。サーバーは同じ順で
/// 受け取り、イベント種別に応じて書き分ける。
pub struct QuicClient {
    endpoint: quinn::Endpoint,
    connection: quinn::Connection,
    control_reader: FramedRead<quinn::RecvStream, LengthDelimitedCodec>,
    control_writer: FramedWrite<quinn::SendStream, LengthDelimitedCodec>,
    bulk_reader: FramedRead<quinn::RecvStream, LengthDelimitedCodec>,
    /// 送信しないが、stream の寿命を接続と揃えるために保持する。
    _bulk_writer: FramedWrite<quinn::SendStream, LengthDelimitedCodec>,
    request_timeout: Duration,
}

impl QuicClient {
    pub async fn connect(
        address: SocketAddr,
        server_name: &str,
        certificate: CertificateDer<'static>,
        limits: impl Into<ClientLimits>,
    ) -> Result<Self, Error> {
        let limits = limits.into();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(certificate)?;
        let mut tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
        tls.alpn_protocols = vec![protocol_wire::REMOTE_QUIC_PROTOCOL.to_vec()];
        tls.enable_early_data = false;
        let mut config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
        config.transport_config(Arc::new(client_transport_config(limits)?));
        let bind = if address.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };
        let mut endpoint = quinn::Endpoint::client(bind.parse()?)?;
        endpoint.set_default_client_config(config);
        let connection = timeout(
            limits.authentication_timeout,
            endpoint.connect(address, server_name)?,
        )
        .await??;
        let (control_send, control_recv) = connection.open_bi().await?;
        let (bulk_send, bulk_recv) = connection.open_bi().await?;
        // QUIC は stream を開いただけでは相手に通知されない。サーバーが 2 本目を
        // accept できるよう、イベント stream に空の preface frame を 1 つ送る。
        let mut bulk_writer = codec(limits).new_write(bulk_send);
        bulk_writer.send(bytes::Bytes::new()).await?;
        Ok(Self {
            endpoint,
            connection,
            control_reader: codec(limits).new_read(control_recv),
            control_writer: codec(limits).new_write(control_send),
            bulk_reader: codec(limits).new_read(bulk_recv),
            _bulk_writer: bulk_writer,
            request_timeout: limits.request_timeout,
        })
    }

    pub async fn send(&mut self, message: &protocol_wire::ClientMessage) -> Result<(), Error> {
        let bytes = serde_json::to_vec(message)?;
        // 書込途中の timeout 後は同じ stream を再利用しない。
        match timeout(
            self.request_timeout,
            self.control_writer.send(bytes::Bytes::from(bytes)),
        )
        .await
        {
            Ok(Ok(())) => Ok(()),
            result => {
                self.connection.close(1u32.into(), b"send failed");
                match result {
                    Ok(Err(error)) => Err(error.into()),
                    _ => Err("send timeout".into()),
                }
            }
        }
    }

    /// 制御 stream から次のメッセージを受け取る。応答・認証・close が届く。
    pub async fn recv(&mut self) -> Result<protocol_wire::ServerMessage, Error> {
        next_message(&mut self.control_reader).await
    }

    /// イベント stream から次のイベントを受け取る。
    pub async fn recv_bulk(&mut self) -> Result<protocol_wire::ServerMessage, Error> {
        next_message(&mut self.bulk_reader).await
    }

    /// 制御とイベントの受信 stream を同時に待つための分割 borrow。
    pub fn readers(
        &mut self,
    ) -> (
        &mut FramedRead<quinn::RecvStream, LengthDelimitedCodec>,
        &mut FramedRead<quinn::RecvStream, LengthDelimitedCodec>,
    ) {
        (&mut self.control_reader, &mut self.bulk_reader)
    }

    pub async fn shutdown(self) {
        self.connection.close(0u32.into(), b"client disconnected");
        self.endpoint.close(0u32.into(), b"client disconnected");
        // 独立 runtime を破棄する前に close packet を送る時間を確保する。
        let _ = timeout(Duration::from_secs(1), self.endpoint.wait_idle()).await;
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn control_writer_mut(
        &mut self,
    ) -> &mut FramedWrite<quinn::SendStream, LengthDelimitedCodec> {
        &mut self.control_writer
    }
}

impl Drop for QuicClient {
    fn drop(&mut self) {
        self.connection.close(0u32.into(), b"client disconnected");
        self.endpoint.close(0u32.into(), b"client disconnected");
    }
}

async fn next_message(
    reader: &mut FramedRead<quinn::RecvStream, LengthDelimitedCodec>,
) -> Result<protocol_wire::ServerMessage, Error> {
    let bytes = reader.next().await.ok_or("connection closed")??;
    Ok(serde_json::from_slice(&bytes)?)
}

/// 再接続待ちの間隔。指数 backoff を 30 秒で頭打ちにする。
pub(crate) fn reconnect_delay(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(5)).min(Duration::from_secs(30))
}

/// keep-alive が idle の内側にあることの回帰。quinn の既定 30 秒へ戻ると購読が切れる。
#[cfg(test)]
mod tests {
    use super::*;

    /// Host が送れるのは `max_message_size` までなので、Client の受信上限もそれに合わせる。
    /// `max_frame_size`（1 MiB）へ戻すと、大きい snapshot の応答が受信時に落ちる。
    #[test]
    fn codec_accepts_the_host_message_upper_bound() {
        let codec = codec(ClientLimits::default()).new_codec();
        assert_eq!(codec.max_frame_length(), 16 * 1024 * 1024);
    }

    #[test]
    fn client_transport_uses_limits_idle_timeout_and_keepalive() {
        let cases = [
            ClientLimits::default(),
            ClientLimits {
                idle_timeout: Duration::from_secs(5),
                ..ClientLimits::default()
            },
            ClientLimits {
                idle_timeout: Duration::from_millis(500),
                ..ClientLimits::default()
            },
        ];
        for limits in cases {
            let config = client_idle_config(limits).unwrap();
            assert_eq!(config.idle, limits.idle_timeout.try_into().unwrap());
            assert!(!config.keepalive.is_zero(), "keep-alive must be non-zero");
            assert!(
                config.keepalive < limits.idle_timeout,
                "keep-alive ({:?}) must stay below the idle timeout ({:?})",
                config.keepalive,
                limits.idle_timeout
            );
            assert!(client_transport_config(limits).is_ok());
        }
        assert!(
            client_idle_config(ClientLimits {
                idle_timeout: Duration::ZERO,
                ..ClientLimits::default()
            })
            .is_err()
        );
        assert!(
            client_idle_config(ClientLimits {
                idle_timeout: Duration::from_micros(999),
                ..ClientLimits::default()
            })
            .is_err()
        );
        let one_ms = client_idle_config(ClientLimits {
            idle_timeout: Duration::from_millis(1),
            ..ClientLimits::default()
        })
        .expect("1ms is the minimum accepted idle timeout");
        assert!(!one_ms.keepalive.is_zero());
        assert!(one_ms.keepalive < Duration::from_millis(1));
    }

    #[test]
    fn reconnect_delay_is_capped_and_grows() {
        let delays: Vec<_> = (0..8).map(reconnect_delay).collect();
        assert_eq!(delays[0], Duration::from_secs(1));
        assert_eq!(delays[1], Duration::from_secs(2));
        assert_eq!(delays[5], Duration::from_secs(30));
        assert_eq!(delays[7], Duration::from_secs(30));
    }
}
