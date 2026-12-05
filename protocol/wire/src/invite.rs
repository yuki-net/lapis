//! ブラウザーへ渡す接続 URL（invite v2）の fragment。
//!
//! fragment だけに接続先と一回限りの token を置き、ページサーバーへは送らない。
//! Host の WebSocket 接続先（`host:port`）と token を 1 つの URL にまとめる。

use std::fmt;

use zeroize::Zeroize;

/// invite v2 の fragment。ページ側の parser と一致させる。
pub const INVITE_FRAGMENT_PREFIX: &str = "#/connect";
pub const INVITE_TOKEN_HEX_LEN: usize = 64;

/// Host の接続先と一回限りの token。
///
/// token はデバッグ出力へ出さない。drop 時に消す。
#[derive(Clone, PartialEq, Eq)]
pub struct InviteFragment {
    host: String,
    token: String,
}

impl InviteFragment {
    /// 値を検証して作る。`host` は `host:port`、`token` は 64 桁 hex。
    pub fn new(host: impl Into<String>, token: impl Into<String>) -> Result<Self, String> {
        let host = host.into();
        if !valid_host_port(&host) {
            return Err("接続先の host:port が不正です".into());
        }
        let token = normalize_hex(&token.into(), INVITE_TOKEN_HEX_LEN, "token")?;
        Ok(Self { host, token })
    }

    /// `#/connect?...` を解析する。query や旧形式は受け付けない。
    pub fn parse(hash: &str) -> Result<Self, String> {
        let query = hash
            .strip_prefix(INVITE_FRAGMENT_PREFIX)
            .and_then(|rest| rest.strip_prefix('?'))
            .ok_or("招待 fragment の形式が不正です")?;
        let mut host = None;
        let mut token = None;
        for pair in query.split('&') {
            let (key, value) = pair
                .split_once('=')
                .ok_or("招待 fragment の項目が不正です")?;
            let slot = match key {
                "host" => &mut host,
                "token" => &mut token,
                _ => return Err("招待 fragment に未知の項目があります".into()),
            };
            if slot.replace(value.to_owned()).is_some() {
                return Err("招待 fragment の項目が重複しています".into());
            }
        }
        let host = host.ok_or("招待 fragment に host がありません")?;
        let token = token.ok_or("招待 fragment に token がありません")?;
        if !valid_host_port(&host) {
            return Err("招待 fragment の host が不正です".into());
        }
        let token = normalize_hex(&token, INVITE_TOKEN_HEX_LEN, "token")?;
        Ok(Self { host, token })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    /// `#/connect?host=...&token=...` を組み立てる。
    pub fn fragment(&self) -> String {
        format!(
            "{INVITE_FRAGMENT_PREFIX}?host={}&token={}",
            self.host, self.token
        )
    }
}

impl fmt::Debug for InviteFragment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InviteFragment")
            .field("host", &self.host)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> InviteFragment {
        InviteFragment::new("100.64.1.2:4787", "ab".repeat(32)).unwrap()
    }

    #[test]
    fn fragment_round_trips() {
        let invite = sample();
        let encoded = invite.fragment();
        assert_eq!(
            encoded,
            format!("#/connect?host=100.64.1.2:4787&token={}", "ab".repeat(32))
        );
        let parsed = InviteFragment::parse(&encoded).unwrap();
        assert_eq!(parsed.host(), invite.host());
        assert_eq!(parsed.token(), invite.token());
    }

    #[test]
    fn only_a_fragment_with_all_fields_is_accepted() {
        let token = "ab".repeat(32);
        assert!(
            InviteFragment::parse(&format!("#/connect?host=127.0.0.1:4787&token={token}")).is_ok()
        );
        // query は fragment ではない。
        assert!(
            InviteFragment::parse(&format!("/connect?host=127.0.0.1:4787&token={token}")).is_err()
        );
        // 旧形式と欠落・重複・未知項目。WebTransport 時代の sha256 / name は受け付けない。
        assert!(InviteFragment::parse(&format!("#/invite?token={token}")).is_err());
        assert!(InviteFragment::parse(&format!("#/connect?token={token}")).is_err());
        assert!(
            InviteFragment::parse(&format!(
                "#/connect?host=127.0.0.1:4787&host=127.0.0.1:4788&token={token}"
            ))
            .is_err()
        );
        assert!(
            InviteFragment::parse(&format!(
                "#/connect?host=127.0.0.1:4787&name=snowfairy-host&token={token}"
            ))
            .is_err()
        );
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
                InviteFragment::new(host, "ab".repeat(32)).is_err(),
                "{host}"
            );
        }
        assert!(InviteFragment::new("127.0.0.1:4787", "short").is_err());
        assert!(!format!("{:?}", sample()).contains(&"ab".repeat(32)));
    }
}
