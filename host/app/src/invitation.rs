//! 招待に載せる Host 側の材料。
//!
//! 接続先の候補は待受開始後に確定するため、材料は待受後に埋める。封筒（リンク）の
//! 組み立ては Client が行い、値の出所はここ 1 箇所に保つ。

use std::{net::SocketAddr, sync::OnceLock};

use host_remote::PairingToken;
use protocol_wire::HostInviteResponse;
use sha2::{Digest, Sha256};

use crate::HostInvitation;

/// 証明書の SAN と揃える、Client が検証する server_name。
const SERVER_NAME: &str = "snowfairy-host";

/// 招待に載せる値。
pub struct InvitationMaterial {
    /// 待受開始後に確定する接続先の候補。先頭が推奨。最初の値を保持する。
    addresses: OnceLock<Vec<SocketAddr>>,
    server_name: String,
    certificate: Vec<u8>,
    certificate_sha256: String,
    host_name: String,
}

impl InvitationMaterial {
    pub fn new(certificate: &[u8]) -> Self {
        Self {
            addresses: OnceLock::new(),
            server_name: SERVER_NAME.to_owned(),
            certificate_sha256: format!("{:x}", Sha256::digest(certificate)),
            certificate: certificate.to_vec(),
            host_name: host_platform::host_name().to_owned(),
        }
    }

    /// 待受開始後に接続先の候補を確定する。確定済みなら何もしない。
    pub fn settle(&self, addresses: Vec<SocketAddr>) {
        let _ = self.addresses.set(addresses);
    }

    /// 接続先の候補（先頭が推奨）。待受開始前は `None`。
    pub fn addresses(&self) -> Option<&[SocketAddr]> {
        self.addresses.get().map(Vec::as_slice)
    }

    /// 既定の接続先。待受開始前は `None`。
    pub fn address(&self) -> Option<SocketAddr> {
        self.addresses()
            .and_then(|addresses| addresses.first().copied())
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    pub fn certificate_sha256(&self) -> &str {
        &self.certificate_sha256
    }

    pub fn host_name(&self) -> &str {
        &self.host_name
    }

    /// 認証済みの Local 接続へ返す招待。接続先は Client が候補から選ぶ。
    pub fn response(
        &self,
        token: &PairingToken,
        workspace_id: &str,
        expires_at: u64,
    ) -> HostInviteResponse {
        HostInviteResponse {
            token: hex(token.secret_bytes()),
            server_name: self.server_name.clone(),
            certificate_sha256: self.certificate_sha256.clone(),
            host_name: self.host_name.clone(),
            workspace_id: workspace_id.to_owned(),
            expires_at,
        }
    }

    /// 既存の招待ファイル。接続先は呼び出し側が確定した値を渡す。
    pub fn invitation(
        &self,
        address: SocketAddr,
        workspace_id: &str,
        name: String,
        token: Vec<u8>,
    ) -> HostInvitation {
        HostInvitation {
            version: 1,
            address,
            server_name: self.server_name.clone(),
            certificate: self.certificate.clone(),
            workspace_id: workspace_id.to_owned(),
            name,
            host_name: self.host_name.clone(),
            token,
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(encoded, "{byte:02x}").expect("string formatting");
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settled() -> InvitationMaterial {
        let material = InvitationMaterial::new(b"certificate");
        material.settle(vec![
            "100.64.1.23:4787".parse().unwrap(),
            "192.168.1.5:4787".parse().unwrap(),
        ]);
        material
    }

    #[test]
    fn material_keeps_the_first_settled_addresses_and_the_fingerprint() {
        let material = InvitationMaterial::new(b"certificate");
        assert_eq!(material.addresses(), None);
        assert_eq!(material.address(), None);
        material.settle(vec!["100.64.1.23:4787".parse().unwrap()]);
        material.settle(vec!["127.0.0.1:1".parse().unwrap()]);
        assert_eq!(
            material.addresses().unwrap(),
            ["100.64.1.23:4787".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(
            material.certificate_sha256(),
            format!("{:x}", Sha256::digest(b"certificate"))
        );
        assert_eq!(material.certificate_sha256().len(), 64);
        assert_eq!(material.server_name(), "snowfairy-host");
        assert!(!material.host_name().trim().is_empty());

        let invitation = material.invitation(
            material.address().unwrap(),
            "workspace-1",
            "project".to_owned(),
            vec![7; 32],
        );
        assert_eq!(invitation.address, "100.64.1.23:4787".parse().unwrap());
        assert_eq!(invitation.certificate, b"certificate");
        assert_eq!(invitation.server_name, "snowfairy-host");
        assert_eq!(invitation.host_name, material.host_name());
        assert_eq!(invitation.workspace_id, "workspace-1");
        assert_eq!(invitation.name, "project");
        assert_eq!(invitation.token, vec![7; 32]);
    }

    #[test]
    fn response_carries_every_value_the_envelope_needs() {
        let material = settled();
        let mut secret = [7; 32];
        let token = PairingToken::from_secret_bytes(&mut secret);
        let response = material.response(&token, "workspace-1", 1_700_000_000);
        assert_eq!(response.token, "07".repeat(32));
        assert_eq!(response.server_name, "snowfairy-host");
        assert_eq!(
            response.certificate_sha256,
            format!("{:x}", Sha256::digest(b"certificate"))
        );
        assert_eq!(response.host_name, material.host_name());
        assert_eq!(response.workspace_id, "workspace-1");
        assert_eq!(response.expires_at, 1_700_000_000);
        // 接続先は候補一覧が持つ。応答には含めない。
        assert_eq!(material.addresses().unwrap().len(), 2);
    }
}
