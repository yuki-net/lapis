//! ClientとHostが共用する接続識別子。

/// Web ページ配信（`snowfairy-web`）の既定ポート。待受の既定値と一致させる。
pub const WEB_PAGE_PORT: u16 = 4747;
pub const REMOTE_QUIC_PROTOCOL: &[u8] = b"snowfairy.v0";

/// Web の接続先の scheme と path。Host は TLS 終端を持たないため `ws` を使う。
pub const WEB_SOCKET_SCHEME: &str = "ws";
pub const WEB_SOCKET_PATH: &str = "/snowfairy";

/// ブラウザーが WebSocket の接続先を組み立てるための非機密情報。
///
/// 接続先は invite v2 の fragment が持ち、ページはそれをここへ渡す。token や
/// Workspace ID は含めない。認証は pairing / credential が担う。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebEndpoint {
    /// Host の WebSocket の URL。`ws://<host>:<port>/snowfairy` の形。
    pub url: String,
}

impl WebEndpoint {
    /// invite v2 の `host:port` から組み立てる。
    pub fn from_host(host: &str) -> Result<Self, String> {
        if !crate::invite::valid_host_port(host) {
            return Err("接続先の host:port が不正です".into());
        }
        Ok(Self {
            url: format!("{WEB_SOCKET_SCHEME}://{host}{WEB_SOCKET_PATH}"),
        })
    }
}
