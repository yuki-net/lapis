//! ブラウザーへ渡す接続 URL（invite v2）の fragment。
//!
//! fragment だけに接続先と一回限りの token を置き、ページサーバーへは送らない。
//! Host 情報（QUIC の host:port・server name・証明書 SHA-256）と token を
//! 1 つの URL にまとめる。

use std::fmt;

use zeroize::Zeroize;

/// invite v2 の fragment。ページ側の parser と一致させる。
pub const INVITE_FRAGMENT_PREFIX: &str = "#/connect";
pub const INVITE_TOKEN_HEX_LEN: usize = 64;
pub const CERTIFICATE_SHA256_LEN: usize = 32;

/// Host の接続先と証明書、一回限りの token。
///
/// token はデバッグ出力へ出さない。drop 時に消す。
#[derive(Clone, PartialEq, Eq)]
pub struct InviteFragment {
    host: String,
    server_name: String,
    certificate_sha256: [u8; CERTIFICATE_SHA256_LEN],
    token: String,
}

impl InviteFragment {
    /// 値を検証して作る。`host` は `host:port`、`token` は 64 桁 hex。
    pub fn new(
        host: impl Into<String>,
        server_name: impl Into<String>,
        certificate_sha256: impl AsRef<[u8]>,
        token: impl Into<String>,
    ) -> Result<Self, String> {
        let host = host.into();
        if !valid_host_port(&host) {
            return Err("接続先の host:port が不正です".into());
        }
        let server_name = server_name.into();
        if !valid_server_name(&server_name) {
            return Err("server name が不正です".into());
        }
        let certificate_sha256 = certificate_sha256.as_ref();
        let certificate_sha256: [u8; CERTIFICATE_SHA256_LEN] = certificate_sha256
            .try_into()
            .map_err(|_| "証明書ハッシュの長さが不正です".to_owned())?;
        let token = normalize_hex(&token.into(), INVITE_TOKEN_HEX_LEN, "token")?;
        Ok(Self {
            host,
            server_name,
            certificate_sha256,
            token,
        })
    }

    /// `#/connect?...` を解析する。query や旧形式は受け付けない。
    pub fn parse(hash: &str) -> Result<Self, String> {
        let query = hash
            .strip_prefix(INVITE_FRAGMENT_PREFIX)
            .and_then(|rest| rest.strip_prefix('?'))
            .ok_or("招待 fragment の形式が不正です")?;
        let mut host = None;
        let mut name = None;
        let mut sha256 = None;
        let mut token = None;
        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or("招待 fragment の項目が不正です")?;
            let slot = match key {
                "host" => &mut host,
                "name" => &mut name,
                "sha256" => &mut sha256,
                "token" => &mut token,
                _ => return Err("招待 fragment に未知の項目があります".into()),
            };
            if slot.replace(value.to_owned()).is_some() {
                return Err("招待 fragment の項目が重複しています".into());
            }
        }
        let host = host.ok_or("招待 fragment に host がありません")?;
        let name = name.ok_or("招待 fragment に name がありません")?;
        let sha256 = sha256.ok_or("招待 fragment に sha256 がありません")?;
        let token = token.ok_or("招待 fragment に token がありません")?;
        if !valid_host_port(&host) {
            return Err("招待 fragment の host が不正です".into());
        }
        if !valid_server_name(&name) {
            return Err("招待 fragment の name が不正です".into());
        }
        let sha256 = decode_hex(&sha256, CERTIFICATE_SHA256_LEN, "sha256")?;
        let token = normalize_hex(&token, INVITE_TOKEN_HEX_LEN, "token")?;
        Ok(Self {
            host,
            server_name: name,
            certificate_sha256: sha256,
            token,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn certificate_sha256(&self) -> &[u8; CERTIFICATE_SHA256_LEN] {
        &self.certificate_sha256
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// `#/connect?host=...&name=...&sha256=...&token=...` を組み立てる。
    pub fn fragment(&self) -> String {
        format!(
            "{INVITE_FRAGMENT_PREFIX}?host={}&name={}&sha256={}&token={}",
            self.host,
            self.server_name,
            encode_hex(&self.certificate_sha256),
            self.token
        )
    }
}

impl fmt::Debug for InviteFragment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InviteFragment")
            .field("host", &self.host)
            .field("server_name", &self.server_name)
            .field("certificate_sha256", &encode_hex(&self.certificate_sha256))
            .field("token", &"[REDACTED]")
            .finish()
    }
}

impl Drop for InviteFragment {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

/// `host:port` を受け付ける。IPv6 は `[addr]:port`。
pub(crate) fn valid_host_port(value: &str) -> bool {
    let Some((host, port)) = split_host_port(value) else {
        return false;
    };
    if port == 0 {
        return false;
    }
    if host.starts_with('[') {
        let inner = &host[1..host.len() - 1];
        return inner
            .parse::<std::net::Ipv6Addr>()
            .is_ok_and(|ip| !ip.is_unspecified());
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return !ip.is_unspecified();
    }
    valid_server_name(host)
}

fn split_host_port(value: &str) -> Option<(&str, u16)> {
    if let Some(rest) = value.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = after.strip_prefix(':')?;
        if port.contains(':') {
            return None;
        }
        let host = &value[..host.len() + 2];
        return Some((host, port.parse().ok()?));
    }
    let (host, port) = value.rsplit_once(':')?;
    if host.is_empty() || host.contains(':') {
        return None;
    }
    Some((host, port.parse().ok()?))
}

/// DNS 名として妥当か。`snowfairy-host` のような server name も含む。
pub(crate) fn valid_server_name(value: &str) -> bool {
    if value.is_empty() || value.len() > 253 {
        return false;
    }
    value.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    })
}

fn normalize_hex(value: &str, hex_len: usize, label: &str) -> Result<String, String> {
    if value.len() != hex_len || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("{label} の形式が不正です"));
    }
    Ok(value.to_ascii_lowercase())
}

fn decode_hex(
    value: &str,
    length: usize,
    label: &str,
) -> Result<[u8; CERTIFICATE_SHA256_LEN], String> {
    let value = normalize_hex(value, length * 2, label)?;
    let mut output = [0u8; CERTIFICATE_SHA256_LEN];
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        let high = hex_digit(pair[0]).ok_or_else(|| format!("{label} の形式が不正です"))?;
        let low = hex_digit(pair[1]).ok_or_else(|| format!("{label} の形式が不正です"))?;
        output[index] = (high << 4) | low;
    }
    Ok(output)
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> InviteFragment {
        InviteFragment::new(
            "100.64.1.2:4787",
            "snowfairy-host",
            [7; CERTIFICATE_SHA256_LEN],
            "ab".repeat(32),
        )
        .unwrap()
    }

    #[test]
    fn fragment_round_trips() {
        let invite = sample();
        let encoded = invite.fragment();
        assert_eq!(
            encoded,
            format!(
                "#/connect?host=100.64.1.2:4787&name=snowfairy-host&sha256={}&token={}",
                "07".repeat(32),
                "ab".repeat(32)
            )
        );
        let parsed = InviteFragment::parse(&encoded).unwrap();
        assert_eq!(parsed.host(), invite.host());
        assert_eq!(parsed.server_name(), invite.server_name());
        assert_eq!(parsed.certificate_sha256(), invite.certificate_sha256());
        assert_eq!(parsed.token(), invite.token());
    }

    #[test]
    fn only_a_fragment_with_all_fields_is_accepted() {
        let token = "ab".repeat(32);
        let sha = "07".repeat(32);
        assert!(
            InviteFragment::parse(&format!(
                "#/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256={sha}&token={token}"
            ))
            .is_ok()
        );
        // query は fragment ではない。
        assert!(
            InviteFragment::parse(&format!(
                "/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256={sha}&token={token}"
            ))
            .is_err()
        );
        // 旧形式と欠落・重複・未知項目。
        assert!(InviteFragment::parse(&format!("#/invite?token={token}")).is_err());
        assert!(
            InviteFragment::parse(&format!(
                "#/connect?name=snowfairy-host&sha256={sha}&token={token}"
            ))
            .is_err()
        );
        assert!(InviteFragment::parse(&format!("#/connect?host=127.0.0.1:4787&host=127.0.0.1:4788&name=snowfairy-host&sha256={sha}&token={token}")).is_err());
        assert!(InviteFragment::parse(&format!("#/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256={sha}&token={token}&workspace=old")).is_err());
    }

    #[test]
    fn host_and_token_are_validated() {
        for host in [
            "0.0.0.0:4787",
            "[::]:4787",
            "127.0.0.1",
            "127.0.0.1:0",
            "example.com:65536",
            "bad name:4787",
        ] {
            assert!(
                InviteFragment::new(host, "snowfairy-host", [0; 32], "ab".repeat(32)).is_err(),
                "{host}"
            );
        }
        assert!(InviteFragment::new("127.0.0.1:4787", "snowfairy-host", [0; 32], "short").is_err());
        assert!(!format!("{:?}", sample()).contains(&"ab".repeat(32)));
    }
}
