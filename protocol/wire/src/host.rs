use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

/// Host に接続する一回限りの招待を発行する。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInviteRequest {}

/// 一回限りの招待。封筒（リンク）の組み立ては Client が行うため、Host は案内先の
/// 候補と証明書の指紋までを返す。認証情報はデバッグ出力へ含めない。
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInviteResponse {
    /// 64 桁 hex の一回限りのトークン。
    pub token: String,
    pub server_name: String,
    /// 証明書の SHA-256（hex）。DER をそのまま配らない。
    pub certificate_sha256: String,
    pub host_name: String,
    /// 招待元の Workspace。
    pub workspace_id: String,
    /// トークンの期限（unix 秒）。
    pub expires_at: u64,
}

/// 招待に載せられる接続先の候補を列挙する。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostAddressListRequest {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostAddressListResponse {
    /// `host:port`。先頭が推奨で、bind アドレスは含めない。
    pub addresses: Vec<String>,
}

/// Host が認識している端末を列挙する。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDeviceListRequest {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDevice {
    pub id: String,
    pub client_id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub last_seen_at: u64,
    #[serde(default)]
    pub is_current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDeviceListResponse {
    pub devices: Vec<HostDevice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDeviceRevokeRequest {
    pub device_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDeviceRevokeResponse {
    pub revoked: bool,
}

impl std::fmt::Debug for HostInviteResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostInviteResponse")
            .field("token", &"[REDACTED]")
            .finish()
    }
}

impl Drop for HostInviteResponse {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_token_is_not_in_debug_output() {
        let response = sample();
        assert!(!format!("{response:?}").contains("secret-token"));
        let encoded = serde_json::to_string(&response).unwrap();
        assert_eq!(
            serde_json::from_str::<HostInviteResponse>(&encoded).unwrap(),
            response
        );
    }

    fn sample() -> HostInviteResponse {
        HostInviteResponse {
            token: "secret-token".into(),
            server_name: "snowfairy-host".into(),
            certificate_sha256: "ab".repeat(32),
            host_name: "workstation".into(),
            workspace_id: "workspace-1".into(),
            expires_at: 1_700_000_000,
        }
    }

    #[test]
    fn address_list_round_trips() {
        let response = HostAddressListResponse {
            addresses: vec!["100.64.1.23:4787".into(), "127.0.0.1:4787".into()],
        };
        let encoded = serde_json::to_string(&response).unwrap();
        assert_eq!(
            serde_json::from_str::<HostAddressListResponse>(&encoded).unwrap(),
            response
        );
    }
}
