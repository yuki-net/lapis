//! Desktop から Local Host の Web 招待と端末を管理する port。
//! Web ページ自体は別プロセスの `snowfairy-web` が配信するため、開始/停止はここに持たない。
use std::path::Path;

pub use protocol_wire::HostDevice;

/// すべての操作はブロッキングし得るため、UI worker から呼び出す。
pub trait WebAccessControl: Send + Sync {
    /// ページ URL に invite v2 の fragment を付けた接続 URL を発行する。
    fn invite(&self, root: &Path, page_url: &str) -> Result<zeroize::Zeroizing<String>, String>;
    fn devices(&self, root: &Path) -> Result<Vec<HostDevice>, String>;
    fn revoke(&self, root: &Path, device_id: &str) -> Result<(), String>;
}
