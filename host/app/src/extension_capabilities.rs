//! 拡張 dispatch 操作と拡張能力の対応。
//!
//! Host は Git の実装も状態も持たない。Git 拡張が公開する v1 操作だけを、
//! その package が宣言した `workspace.git.read` / `workspace.git.write` の承認に
//! 対応付ける。承認されていない操作は dispatch しない（承認済みコマンド実行）。

/// 拡張が宣言する能力の版。manifest と照合する。
pub(crate) const CAPABILITY_VERSION: &str = "1.0.0";

pub(crate) const READ_CAPABILITY: &str = "workspace.git.read";
pub(crate) const WRITE_CAPABILITY: &str = "workspace.git.write";

/// dispatch 操作が必要とする能力。読み取りと書き込みを分ける。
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
    }
}
