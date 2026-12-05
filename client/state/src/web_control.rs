//! Desktop から Local Host の Web 招待と端末を管理する port。
//! Web ページ自体は別プロセスの `snowfairy-web` が配信するため、開始/停止はここに持たない。
use std::path::Path;

pub use protocol_wire::HostDevice;

/// すべての操作はブロッキングし得るため、UI worker から呼び出す。
pub trait WebAccessControl: Send + Sync {
    /// 招待リンクに入れられる接続先アドレスの候補を返す。招待は発行しない。
    fn addresses(&self, root: &Path) -> Result<Vec<String>, String>;
    /// 選んだ接続先で一回限りの招待リンクを発行する。
    fn invite(&self, root: &Path, address: &str) -> Result<zeroize::Zeroizing<String>, String>;
    fn devices(&self, root: &Path) -> Result<Vec<HostDevice>, String>;
    fn revoke(&self, root: &Path, device_id: &str) -> Result<(), String>;
}
