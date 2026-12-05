//! 招待リンク（`snowfairy://connect?…`）の query。
//!
//! 発行するリンクは 1 本で、Desktop アプリは scheme として、Web クライアントは
//! ページの `#/connect` fragment として同じ query を受ける。接続先は Host が返す
//! 候補から選んだ 1 本。証明書は DER ではなく sha256 指紋で運ぶ。

use std::fmt;

use zeroize::Zeroize;

/// アプリ用リンクの scheme。Web 側の parser と一致させる。
pub const INVITE_SCHEME: &str = "snowfairy://connect";
/// ページの fragment。query は scheme のものと同一。
pub const INVITE_FRAGMENT_PREFIX: &str = "#/connect";
pub const INVITE_TOKEN_HEX_LEN: usize = 64;
pub const INVITE_SHA256_HEX_LEN: usize = 64;

/// 接続先と一回限りの token、証明書の指紋。
///
/// token はデバッグ出力へ出さない。drop 時に消す。
#[derive(Clone, PartialEq, Eq)]
pub struct InviteFragment {
    host: String,
    token: String,
    sha256: String,
}

impl InviteFragment {
    /// 値を検証して作る。`host` は `host:port`、`token` と `sha256` は 64 桁 hex。
    pub fn new(
        host: impl Into<String>,
        token: impl Into<String>,
        sha256: impl Into<String>,
    ) -> Result<Self, String> {
        let host = host.into();
        if !valid_host_port(&host) {
            return Err("接続先の host:port が不正です".into());
        }
        let token = normalize_hex(&token.into(), INVITE_TOKEN_HEX_LEN, "token")?;
        let sha256 = normalize_hex(&sha256.into(), INVITE_SHA256_HEX_LEN, "sha256")?;
        Ok(Self {
            host,
            token,
            sha256,
        })
    }

    /// `snowfairy://connect?…` と `#/connect?…` のどちらも解析する。
    pub fn parse(input: &str) -> Result<Self, String> {
        let query = input
            .strip_prefix(INVITE_SCHEME)
            .or_else(|| input.strip_prefix(INVITE_FRAGMENT_PREFIX))
            .and_then(|rest| rest.strip_prefix('?'))
            .ok_or("招待リンクの形式が不正です")?;
        let mut host = None;
        let mut token = None;
        let mut sha256 = None;
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or("招待リンクの項目が不正です")?;
            let slot = match key {
                "host" => &mut host,
                "token" => &mut token,
                "sha256" => &mut sha256,
                _ => return Err("招待リンクに未知の項目があります".into()),
            };
            if slot.replace(value.to_owned()).is_some() {
                return Err("招待リンクの項目が重複しています".into());
            }
        }
        let host = host.ok_or("招待リンクに host がありません")?;
        let token = token.ok_or("招待リンクに token がありません")?;
        let sha256 = sha256.ok_or("招待リンクに sha256 がありません")?;
        Self::new(host, token, sha256)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// アプリ用リンク `snowfairy://connect?…`。
    pub fn url(&self) -> String {
        format!(
            "{INVITE_SCHEME}?host={}&token={}&sha256={}",
            self.host, self.token, self.sha256
        )
    }

    /// ページの fragment `#/connect?…`。query は `url` と同一。
    pub fn fragment(&self) -> String {
        format!(
            "{INVITE_FRAGMENT_PREFIX}?host={}&token={}&sha256={}",
            self.host, self.token, self.sha256
        )
    }
}

impl fmt::Debug for InviteFragment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InviteFragment")
            .field("host", &self.host)
            .field("token", &"[REDACTED]")
            .field("sha256", &self.sha256)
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
        InviteFragment::new("100.64.1.2:4787", "ab".repeat(32), "cd".repeat(32)).unwrap()
    }

    #[test]
    fn app_link_and_page_fragment_carry_the_same_query() {
        let invite = sample();
        assert_eq!(
            invite.url(),
            format!(
                "snowfairy://connect?host=100.64.1.2:4787&token={}&sha256={}",
                "ab".repeat(32),
                "cd".repeat(32)
            )
        );
        assert_eq!(
            invite.fragment(),
            format!(
                "#/connect?host=100.64.1.2:4787&token={}&sha256={}",
                "ab".repeat(32),
                "cd".repeat(32)
            )
        );
        for encoded in [invite.url(), invite.fragment()] {
            let parsed = InviteFragment::parse(&encoded).unwrap();
            assert_eq!(parsed.host(), invite.host());
            assert_eq!(parsed.token(), invite.token());
            assert_eq!(parsed.sha256(), invite.sha256());
        }
    }

    #[test]
    fn only_a_link_with_all_fields_is_accepted() {
        let token = "ab".repeat(32);
        let sha256 = "cd".repeat(32);
        let full = format!("snowfairy://connect?host=127.0.0.1:4787&token={token}&sha256={sha256}");
        assert!(InviteFragment::parse(&full).is_ok());
        assert!(
            InviteFragment::parse(&format!(
                "#/connect?host=127.0.0.1:4787&token={token}&sha256={sha256}"
            ))
            .is_ok()
        );
        // scheme の無い query と旧形式は受け付けない。
        assert!(
            InviteFragment::parse(&format!(
                "connect?host=127.0.0.1:4787&token={token}&sha256={sha256}"
            ))
            .is_err()
        );
        assert!(InviteFragment::parse(&format!("#/invite?token={token}")).is_err());
        // 欠落・重複・未知項目。
        assert!(
            InviteFragment::parse(&format!(
                "snowfairy://connect?host=127.0.0.1:4787&token={token}"
            ))
            .is_err()
        );
        assert!(
            InviteFragment::parse(&format!(
                "snowfairy://connect?token={token}&sha256={sha256}"
            ))
            .is_err()
        );
        assert!(
            InviteFragment::parse(&format!(
                "snowfairy://connect?host=127.0.0.1:4787&host=127.0.0.1:4788&token={token}&sha256={sha256}"
            ))
            .is_err()
        );
        assert!(
            InviteFragment::parse(&format!(
                "snowfairy://connect?host=127.0.0.1:4787&name=snowfairy-host&token={token}&sha256={sha256}"
            ))
            .is_err()
        );
    }

    #[test]
    fn host_token_and_fingerprint_are_validated() {
        let token = "ab".repeat(32);
        let sha256 = "cd".repeat(32);
        for host in [
            "0.0.0.0:4787",
            "[::]:4787",
            "127.0.0.1",
            "127.0.0.1:0",
            "example.com:65536",
            "bad name:4787",
        ] {
            assert!(
                InviteFragment::new(host, token.clone(), sha256.clone()).is_err(),
                "{host}"
            );
        }
        assert!(InviteFragment::new("127.0.0.1:4787", "short", sha256.clone()).is_err());
        assert!(InviteFragment::new("127.0.0.1:4787", token.clone(), "short").is_err());
        let debug = format!("{:?}", sample());
        assert!(!debug.contains(&"ab".repeat(32)));
        assert!(debug.contains(&"cd".repeat(32)));
    }
}
