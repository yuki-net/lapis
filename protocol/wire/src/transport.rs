//! ClientとHostが共用する接続識別子。
use crate::invite::CERTIFICATE_SHA256_LEN;
pub const REMOTE_WEBSOCKET_PATH: &str = "/remote";

/// Web ページ配信（`snowfairy-web`）の既定ポート。待受の既定値と一致させる。
pub const WEB_PAGE_PORT: u16 = 4747;
pub const REMOTE_WEBSOCKET_PROTOCOL: &str = "lapis.v0";
pub const REMOTE_QUIC_PROTOCOL: &[u8] = b"lapis.v0";

/// ブラウザーが WebTransport の接続先を組み立てるための非機密情報。
///
/// 接続先は invite v2 の fragment が持ち、ページはそれをここへ渡す。証明書は DER ではなく
/// SHA-256 ハッシュだけを扱う（`serverCertificateHashes` が要求する形式）。
/// token や Workspace ID は含めない。認証は pairing / credential が担う。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebTransportEndpoint {
    /// WebTransport の URL。`https://<host>:<port>/lapis` の形。
    pub url: String,
    /// 証明書 DER の SHA-256。
    pub certificate_sha256: Vec<u8>,
}

impl WebTransportEndpoint {
    /// invite v2 の `host:port` と証明書ハッシュから組み立てる。
    pub fn from_host(host: &str, certificate_sha256: &[u8]) -> Result<Self, String> {
        if !crate::invite::valid_host_port(host) {
            return Err("接続先の host:port が不正です".into());
        }
        if certificate_sha256.len() != CERTIFICATE_SHA256_LEN {
            return Err("証明書ハッシュの長さが不正です".into());
        }
        Ok(Self {
            url: format!("https://{host}/lapis"),
            certificate_sha256: certificate_sha256.to_vec(),
        })
    }
}

/// 証明書ハッシュの計算。wire が使うのは SHA-256 だけ。
pub fn sha256(bytes: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().to_vec()
}
