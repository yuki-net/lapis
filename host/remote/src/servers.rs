//! QUIC と WebSocket の待ち受けをまとめて用意する。
//!
//! Desktop は QUIC（UDP）、ブラウザーは WebSocket（TCP）で同じ `ip:port` へ接続する。
//! 2 つは別の protocol なので、待ち受けも同じ番号で揃える必要がある。

use std::{net::SocketAddr, sync::Arc};

use crate::{
    QuicServer, RemoteLimits, RemoteRequestHandler, SharedRemoteAuth, Tls13ServerConfig,
    WebSocketServer,
};

/// port 0 で TCP が埋まっていたときに選び直す回数。
///
/// UDP と TCP の空き番号が衝突する確率は低く、数回で足りる。
const PORT_ATTEMPTS: usize = 4;

/// QUIC と WebSocket を同じアドレスで待ち受ける組。
pub struct RemoteServers {
    quic: QuicServer,
    websocket: WebSocketServer,
}

impl RemoteServers {
    /// 同じアドレスで QUIC（UDP）と WebSocket（TCP）を待ち受ける。
    ///
    /// QUIC の port 0 は UDP の空き番号を選ぶだけで、同じ番号の TCP が空いている保証は
    /// 無い。TCP を待ち受けられなければ QUIC ごと捨てて選び直す。固定 port を渡した
    /// 場合は選び直さず、指定どおり失敗させる。
    pub async fn bind(
        address: SocketAddr,
        tls: Tls13ServerConfig,
        auth: SharedRemoteAuth,
        handler: Arc<dyn RemoteRequestHandler>,
        limits: RemoteLimits,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let mut attempt = 1;
        loop {
            let quic =
                QuicServer::bind(address, tls.clone(), auth.clone(), handler.clone(), limits)
                    .await?;
            let listening = quic.listening_address()?;
            match WebSocketServer::bind(listening, auth.clone(), handler.clone(), limits).await {
                Ok(websocket) => return Ok(Self { quic, websocket }),
                Err(error) if address.port() == 0 && attempt < PORT_ATTEMPTS => {
                    eprintln!("WebSocketのport {listening} を選び直します: {error}");
                    quic.shutdown().await;
                    attempt += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// QUIC の待ち受けアドレス。招待へ載せるのはこちらで、WebSocket も同じ番号を使う。
    pub fn listening_address(
        &self,
    ) -> Result<SocketAddr, Box<dyn std::error::Error + Send + Sync>> {
        Ok(self.quic.listening_address()?)
    }

    /// 待ち受けを止め、接続中の Session を切断する。
    pub async fn shutdown(self) {
        self.websocket.shutdown().await;
        self.quic.shutdown().await;
    }
}
