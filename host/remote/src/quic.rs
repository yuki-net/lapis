use std::{net::SocketAddr, sync::Arc, time::Instant};

use quinn::crypto::rustls::QuicServerConfig;
use tokio::task::{JoinHandle, JoinSet};

use crate::{
    RemoteLimits, RemoteRequestHandler, SharedRemoteAuth, Tls13ServerConfig,
    connection::{EndpointState, MAX_CONNECTIONS, codec, handle_socket},
    socket::{RemoteSocket, bulk_writer},
};

pub const QUIC_PROTOCOL: &[u8] = protocol_wire::REMOTE_QUIC_PROTOCOL;
type Error = Box<dyn std::error::Error + Send + Sync>;

/// QUIC の接続確立を待つ上限。Desktop は接続直後に stream を開く。
const SETUP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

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
        tls.alpn_protocols = vec![QUIC_PROTOCOL.to_vec()];
        let mut config =
            quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
        let mut transport = quinn::TransportConfig::default();
        // Desktop は制御・イベント用に bidi stream を 2 本開く。余裕を持たせる。
        transport.max_concurrent_bidi_streams(8u32.into());
        transport.max_concurrent_uni_streams(8u32.into());
        transport.max_idle_timeout(Some(limits.idle_timeout().duration().try_into()?));
        config.transport_config(Arc::new(transport));
        let endpoint = quinn::Endpoint::server(config, address)?;
        let listener = endpoint.clone();
        let state = EndpointState::new(auth, handler, limits);
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    incoming = listener.accept() => {
                        let Some(incoming) = incoming else { break };
                        let peer = incoming.remote_address();
                        if connections.len() >= MAX_CONNECTIONS || !state.authentication_attempts.allows(peer.ip(), Instant::now()) {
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

async fn accept_connection(incoming: quinn::Incoming, state: EndpointState, peer: SocketAddr) {
    let connection = match tokio::time::timeout(SETUP_TIMEOUT, incoming).await {
        Ok(Ok(connection)) => connection,
        _ => {
            state
                .authentication_attempts
                .record_failure(peer.ip(), Instant::now());
            return;
        }
    };
    let streams = tokio::time::timeout(SETUP_TIMEOUT, async {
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
    let bulk = bulk_writer(codec(state.limits).new_write(bulk_send));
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
