use std::{net::SocketAddr, sync::Arc, time::Instant};

use quinn::crypto::rustls::QuicServerConfig;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::codec::LengthDelimitedCodec;

use crate::{
    RemoteLimits, RemoteRequestHandler, SharedRemoteAuth, Tls13ServerConfig,
    rate_limit::AuthenticationAttemptLimiter,
    server::{EndpointState, handle_socket},
    socket::RemoteSocket,
    webtransport::{self, SessionError},
};

pub const QUIC_PROTOCOL: &[u8] = protocol_wire::REMOTE_QUIC_PROTOCOL;
type Error = Box<dyn std::error::Error + Send + Sync>;

/// 呼出元のTokio runtime上で動作する。接続終了はHostの終了を意味しない。
pub struct QuicServer {
    endpoint: quinn::Endpoint,
    task: Option<JoinHandle<()>>,
}

impl QuicServer {
    pub async fn bind(
        address: SocketAddr,
        tls: Tls13ServerConfig,
        auth: SharedRemoteAuth,
        handler: Arc<dyn RemoteRequestHandler>,
        limits: RemoteLimits,
    ) -> Result<Self, Error> {
        if !auth
            .lock()
            .map_err(|_| "authentication state unavailable")?
            .is_enabled()
        {
            return Err("remote access is disabled".into());
        }
        let mut tls = (*tls.into_inner()).clone();
        tls.alpn_protocols = vec![
            QUIC_PROTOCOL.to_vec(),
            webtransport::ALPN.as_bytes().to_vec(),
        ];
        // WebTransport は 0-RTT の再開を前提にしないが、ブラウザーは TLS 1.3 の
        // セッション再開情報を期待するため、early data は許可する。
        tls.max_early_data_size = u32::MAX;
        let mut config =
            quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
        let mut transport = quinn::TransportConfig::default();
        // Desktop は 1 本の bidi stream を使い、ブラウザーの WebTransport は
        // 制御・QPACK・CONNECT の uni/bidi stream を開くため、両方を許可する。
        transport.max_concurrent_bidi_streams(8u32.into());
        transport.max_concurrent_uni_streams(8u32.into());
        transport.max_idle_timeout(Some(limits.idle_timeout().duration().try_into()?));
        config.transport_config(Arc::new(transport));
        let endpoint = quinn::Endpoint::server(config, address)?;
        let listener = endpoint.clone();
        let state = EndpointState {
            auth,
            handler,
            limits,
            authentication_attempts: AuthenticationAttemptLimiter::new(
                limits.authentication_rate_limit(),
            ),
        };
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    incoming = listener.accept() => {
                        let Some(incoming) = incoming else { break };
                        let peer = incoming.remote_address();
                        if connections.len() >= 128 || !state.authentication_attempts.allows(peer.ip(), Instant::now()) {
                            incoming.refuse();
                            continue;
                        }
                        let state = state.clone();
                        connections.spawn(accept_connection(incoming, state, peer));
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
            connections.abort_all();
            while connections.join_next().await.is_some() {}
        });
        Ok(Self {
            endpoint,
            task: Some(task),
        })
    }

    pub fn listening_address(&self) -> Result<SocketAddr, std::io::Error> {
        self.endpoint.local_addr()
    }

    pub async fn shutdown(mut self) {
        self.endpoint.close(0u32.into(), b"host shutting down");
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        self.endpoint.wait_idle().await;
    }
}

impl Drop for QuicServer {
    fn drop(&mut self) {
        self.endpoint.close(0u32.into(), b"host shutting down");
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn codec(limits: RemoteLimits) -> tokio_util::codec::length_delimited::Builder {
    let mut builder = LengthDelimitedCodec::builder();
    builder.max_frame_length(limits.max_message_size().bytes());
    builder
}

/// 1 接続の最初の stream で経路を決める。
///
/// Desktop は接続直後に bidi stream を 1 本開く。ブラウザーの WebTransport は
/// 接続直後に制御用の uni stream を開くため、どちらが先に来たかで経路を選ぶ。
/// 経路を選んだら、その接続ではもう一方の形式を扱わない。
/// 1 接続の経路を ALPN で決める。
///
/// Desktop は `snowfairy.v0`、ブラウザーの WebTransport は `h3` を交渉する。
/// ALPN が違えば同じ QUIC endpoint でも取り違えが起きない。
/// 決定後は経路ごとに stream を消費するため、ここで Tls13ServerConfig に
/// 両方の ALPN を提示しておく必要がある。
async fn accept_connection(incoming: quinn::Incoming, state: EndpointState, peer: SocketAddr) {
    let setup = webtransport::SETUP_TIMEOUT;
    let connection = match tokio::time::timeout(setup, incoming).await {
        Ok(Ok(connection)) => connection,
        _ => {
            state
                .authentication_attempts
                .record_failure(peer.ip(), Instant::now());
            return;
        }
    };
    let negotiated = connection
        .handshake_data()
        .and_then(|data| data.downcast::<quinn::crypto::rustls::HandshakeData>().ok())
        .and_then(|data| data.protocol);
    if negotiated.as_deref() == Some(webtransport::ALPN.as_bytes()) {
        if serve_webtransport(connection, &state, peer).await.is_err() {
            state
                .authentication_attempts
                .record_failure(peer.ip(), Instant::now());
        }
        return;
    }
    let streams = tokio::time::timeout(setup, async {
        let (control_send, control_recv) = connection.accept_bi().await?;
        let (bulk_send, bulk_recv) = connection.accept_bi().await?;
        Ok::<_, quinn::ConnectionError>((control_send, control_recv, bulk_send, bulk_recv))
    })
    .await;
    let Ok(Ok((control_send, control_recv, bulk_send, bulk_recv))) = streams else {
        // 2 本目を開かない peer（多重 stream 以前の Desktop）はここで切る。
        // 認証材料をまだ受け取っていないため、認証失敗としては数えない。数えると
        // 版の不一致が「認証の失敗が続いている」ように見え、rate limit も消費する。
        connection.close(0u32.into(), b"quic stream setup failed");
        return;
    };
    // 高頻度 stream はサーバーから Client への一方向にだけ使う。受信側は
    // Client が閉じたことを検出するために保持する。
    let _ = bulk_recv;
    let bulk = crate::socket::bulk_writer(codec(state.limits).new_write(bulk_send));
    handle_socket(
        RemoteSocket::Quic {
            connection,
            reader: Box::new(codec(state.limits).new_read(control_recv)),
            writer: Box::new(codec(state.limits).new_write(control_send)),
            bulk,
        },
        state,
        peer,
    )
    .await;
}

/// ブラウザーの WebTransport 接続を、1 セッション = 1 Session として処理する。
///
/// セッションの寿命は Desktop と同じ規則で管理し、切断時は attachment だけを
/// 解除する。再接続は新しい接続で行う。
async fn serve_webtransport(
    connection: quinn::Connection,
    state: &EndpointState,
    peer: SocketAddr,
) -> Result<(), SessionError> {
    let (reader, writer) = webtransport::accept(connection).await?;
    let reader = Box::new(codec(state.limits).new_read(reader));
    let writer = Box::new(codec(state.limits).new_write(writer));
    handle_socket(
        RemoteSocket::WebTransport { reader, writer },
        state.clone(),
        peer,
    )
    .await;
    Ok(())
}
