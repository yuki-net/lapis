//! 拡張 dispatch 操作と拡張能力の対応。
//!
//! Host は Git の実装も状態も持たない。Git 拡張が公開する v1 操作だけを、
//! その package が宣言した `workspace.git.read` / `workspace.git.write` の承認に
//! 対応付ける。承認されていない操作は dispatch しない（承認済みコマンド実行）。

/// 拡張が宣言する能力の版。manifest と照合する。
pub(crate) const CAPABILITY_VERSION: &str = "1.0.0";

pub(crate) const READ_CAPABILITY: &str = "workspace.git.read";
pub(crate) const WRITE_CAPABILITY: &str = "workspace.git.write";

/// Git 拡張の package identity。Host と Client が同じ拡張を指すために固定する。
pub(crate) const GIT_EXTENSION_ID: &str = "lapis.git";

/// worktree の path 解決と破棄の操作名。破棄前の使用中チェックに使う。
pub(crate) const WORKTREE_OPERATION: &str = "git.v1.worktree";
pub(crate) const DISCARD_WORKTREE_OPERATION: &str = "git.v1.discard_worktree";

/// dispatch 操作が必要とする能力。読み取りと書き込みを分ける。
///
/// 未知の `git.v1.*` は書き込みとして扱う（fail-open にしない）。拡張が新しい操作を
/// 足しても、Host が未分類のまま承認なしで実行することはない。
pub(crate) fn required_capability(operation: &str) -> Option<&'static str> {
    match operation {
        "git.v1.repositories"
        | "git.v1.status"
        | "git.v1.diff"
        | "git.v1.worktrees"
        | "git.v1.worktree" => Some(READ_CAPABILITY),
        "git.v1.action"
        | "git.v1.create_worktree"
        | "git.v1.import_file"
        | "git.v1.discard_worktree" => Some(WRITE_CAPABILITY),
        operation if operation.starts_with("git.v1.") => Some(WRITE_CAPABILITY),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operations_map_to_read_or_write_capability() {
        for operation in [
            "git.v1.repositories",
            "git.v1.status",
            "git.v1.diff",
            "git.v1.worktrees",
            "git.v1.worktree",
        ] {
            assert_eq!(required_capability(operation), Some(READ_CAPABILITY));
        }
        for operation in [
            "git.v1.action",
            "git.v1.create_worktree",
            "git.v1.import_file",
            "git.v1.discard_worktree",
        ] {
            assert_eq!(required_capability(operation), Some(WRITE_CAPABILITY));
        }
        assert_eq!(required_capability("lapis.system.workspace_event"), None);
        assert_eq!(required_capability("echo.v1.echo"), None);
        // 未知の git.v1.* は読み取りに倒さず、書き込みとして扱う。
        assert_eq!(
            required_capability("git.v1.unknown"),
            Some(WRITE_CAPABILITY)
        );
    }
}
