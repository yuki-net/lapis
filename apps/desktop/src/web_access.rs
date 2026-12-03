//! ローカル Web へ接続するための表示情報と、Host の招待・端末管理。
//!
//! Web ページ自体は別プロセスの `snowfairy-web` が配信するため、ページの開始/停止は
//! ここには持たない。ページ URL は設定値（未設定なら既定ポートの loopback）を使う。

use std::path::Path;

use client_state::{HostDevice, WebAccess, WebAccessControl, split_host_port};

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
    fn invite(&self, root: &Path, page_url: &str) -> Result<zeroize::Zeroizing<String>, String> {
        let workspace = self.workspace(root)?;
        let page_url = page_url.trim();
        // ブラウザーが見るホストはページ URL のホスト。QUIC の port は Host の接続先から取る。
        let (page_host, _) = split_host_port(page_url).ok_or("Web のページ URL が不正です")?;
        let Some(connection) = self.0.local_connection(root) else {
            return Err("Local Host の接続情報がありません".into());
        };
        let token = self
            .0
            .issue_web_invitation(workspace)
            .map_err(|error| error.to_string())?;
        let invite = protocol_wire::InviteFragment::new(
            format!("{page_host}:{}", connection.address.port()),
            connection.server_name.clone(),
            protocol_wire::sha256(&connection.certificate),
            token.as_str(),
        )?;
        Ok(zeroize::Zeroizing::new(format!(
            "{page_url}{}",
            invite.fragment()
        )))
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
