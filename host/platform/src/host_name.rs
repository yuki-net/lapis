//! 利用者へ表示する Host 名の検出。
//!
//! `host_id` は内部の識別子なので表示に使わない。表示名は OS のホスト名から作り、
//! Tailscale のマシン名などを使いたい場合は `SNOWFAIRY_HOST_NAME` で上書きする。

use std::sync::OnceLock;

/// 表示用の Host 名。空にはならない。
pub fn host_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        if let Ok(configured) = std::env::var("SNOWFAIRY_HOST_NAME") {
            let configured = configured.trim();
            if !configured.is_empty() {
                return configured.to_owned();
            }
        }
        sysinfo::System::host_name()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Host".to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_name_is_never_empty() {
        assert!(!host_name().trim().is_empty());
    }
}
