//! Host が使う Git port の登録口 (#446 part 1)。
//!
//! port の trait 自体は `protocol/types/git` の `GitBackend` をそのまま使う。
//! 具体実装（`extensions/git/adapter`）への依存は Host 側が持たず、
//! 入口となる crate が [`register`] で実行時に登録する。
//! part 2 で wire 側が汎用拡張ディスパッチへ移れば、この登録も不要になる。

use std::sync::{Arc, OnceLock};

static BACKEND: OnceLock<Arc<dyn git::GitBackend>> = OnceLock::new();

/// Git 実装を登録する。既に登録済みの場合は何もしない。
pub fn register(backend: Arc<dyn git::GitBackend>) {
    let _ = BACKEND.set(backend);
}

/// 登録済みの Git 実装を返す。未登録なら `None`。
pub fn registered() -> Option<Arc<dyn git::GitBackend>> {
    BACKEND.get().cloned()
}
