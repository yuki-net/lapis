//! ローカル Web へ接続するための表示情報と、Host の招待・端末管理。
//!
//! Web ページ自体は別プロセスの `snowfairy-web` が配信するため、ページの開始/停止は
//! ここには持たない。招待リンクの接続先は Host が返す候補から選ぶ。

use std::path::Path;

use client_state::{HostDevice, WebAccess, WebAccessControl};

/// 接続ページに表示する Web の情報。候補アドレスは保存せず、既定の loopback だけを出す。
pub(super) fn local_web_access() -> WebAccess {
    WebAccess::new(protocol_wire::WEB_PAGE_PORT, Vec::new(), None).with_loopback_fallback()
}

/// Desktop から Local Host の招待発行と端末管理を行う操作の実装。
pub(super) struct LocalWebAccess(pub host_app::BackendClient);

impl LocalWebAccess {
    fn workspace(&self, root: &Path) -> Result<protocol_wire::WorkspaceId, String> {
        self.0
            .register_workspace(root)
            .map_err(|error| error.to_string())
    }
}

impl WebAccessControl for LocalWebAccess {
    fn addresses(&self, root: &Path) -> Result<Vec<String>, String> {
        self.0
            .web_addresses(self.workspace(root)?)
            .map_err(|error| error.to_string())
    }

    fn invite(&self, root: &Path, address: &str) -> Result<zeroize::Zeroizing<String>, String> {
        let workspace = self.workspace(root)?;
        let invitation = self
            .0
            .issue_web_invitation(workspace)
            .map_err(|error| error.to_string())?;
        let invite = protocol_wire::InviteFragment::new(
            address.trim(),
            invitation.token.as_str(),
            &invitation.certificate_sha256,
        )?;
        Ok(zeroize::Zeroizing::new(invite.url()))
    }

    fn devices(&self, root: &Path) -> Result<Vec<HostDevice>, String> {
        self.0
            .managed_devices(self.workspace(root)?)
            .map_err(|error| error.to_string())
    }

    fn revoke(&self, root: &Path, device_id: &str) -> Result<(), String> {
        match self
            .0
            .revoke_managed_device(self.workspace(root)?, device_id.to_owned())
        {
            Ok(true) => Ok(()),
            Ok(false) => Err("端末が見つかりません".into()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_is_always_available_for_display() {
        let access = local_web_access();
        assert!(
            access
                .addresses()
                .iter()
                .any(|address| address.host == "127.0.0.1")
        );
        assert_eq!(access.page_port, 4747);
    }
}
