//! Host の Git port へ `extensions/git/adapter` の実装を渡す glue。
//!
//! #446 part 1 の暫定層。`host/app` と `host/adapters/local` は extensions/git
//! へ直接依存せず、ここで作った実装を `host::git_port` へ実行時に登録する。
//! part 2 で wire 側が汎用拡張ディスパッチへ移れば、この crate ごと削除する。

use std::sync::Arc;

/// Local Host の既定の Git 実装を port の trait object として返す。
pub fn user_default() -> Arc<dyn git::GitBackend> {
    Arc::new(local_git::LocalGitBackend::user_default())
}
