//! 拡張 dispatch 操作と拡張能力の対応。
//!
//! Host は Git の実装も状態も持たない。Git 拡張が公開する v1 操作だけを、
//! その package が宣言した `workspace.git.read` / `workspace.git.write` の承認に
//! 対応付ける。承認されていない操作は dispatch しない（承認済みコマンド実行）。

pub(crate) const READ_CAPABILITY: &str = "workspace.git.read";
pub(crate) const WRITE_CAPABILITY: &str = "workspace.git.write";

/// Git 拡張の package identity。Host と Client が同じ拡張を指すために固定する。
pub(crate) const GIT_EXTENSION_ID: &str = "lapis.git";

/// worktree の path 解決と破棄の操作名。破棄前の使用中チェックに使う。
pub(crate) const WORKTREE_OPERATION: &str = "git.v1.worktree";
pub(crate) const DISCARD_WORKTREE_OPERATION: &str = "git.v1.discard_worktree";

/// dispatch 操作が必要とする能力。読み取りと書き込みを分ける。
///
/// Git の action の種類は Host が知らない。読み取り専用 action は拡張が
/// `git.v1.read`、変更 action は `git.v1.action` として送り、拡張が
/// `GitAction::is_mutation` で読み取り操作の変更を拒否する。未知の `git.v1.*` は
/// 書き込みとして扱う（fail-open にしない）。拡張が新しい操作を足しても、Host が
/// 未分類のまま承認なしで実行することはない。
pub(crate) fn required_capability(
    request: &client_api::HostExtensionDispatchRequest,
) -> Option<&'static str> {
    match request.operation.as_str() {
        "git.v1.repositories"
        | "git.v1.status"
        | "git.v1.diff"
        | "git.v1.read"
        | "git.v1.worktrees"
        | "git.v1.worktree" => Some(READ_CAPABILITY),
        "git.v1.create_worktree"
        | "git.v1.import_file"
        | "git.v1.discard_worktree"
        | "git.v1.action" => Some(WRITE_CAPABILITY),
        operation if operation.starts_with("git.v1.") => Some(WRITE_CAPABILITY),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn capability(operation: &str, payload: Value) -> Option<&'static str> {
        required_capability(&client_api::HostExtensionDispatchRequest {
            id: GIT_EXTENSION_ID.to_owned(),
            operation: operation.to_owned(),
            payload: payload.to_string(),
        })
    }

    #[test]
    fn operations_map_to_read_or_write_capability() {
        for operation in [
            "git.v1.repositories",
            "git.v1.status",
            "git.v1.diff",
            "git.v1.read",
            "git.v1.worktrees",
            "git.v1.worktree",
        ] {
            assert_eq!(capability(operation, json!({})), Some(READ_CAPABILITY));
        }
        for operation in [
            "git.v1.action",
            "git.v1.create_worktree",
            "git.v1.import_file",
            "git.v1.discard_worktree",
        ] {
            assert_eq!(capability(operation, json!({})), Some(WRITE_CAPABILITY));
        }
        assert_eq!(capability("lapis.system.workspace_event", json!({})), None);
        assert_eq!(capability("echo.v1.echo", json!({})), None);
        // 未知の git.v1.* は読み取りに倒さず、書き込みとして扱う。
        assert_eq!(
            capability("git.v1.unknown", json!({})),
            Some(WRITE_CAPABILITY)
        );
    }

    #[test]
    fn action_capability_does_not_depend_on_the_payload() {
        // 読み取り専用 action も `git.v1.action` で送れば書き込み扱い。
        for action in [
            "diff", "history", "branches", "stashes", "stage", "commit", "push",
        ] {
            assert_eq!(
                capability(
                    "git.v1.action",
                    json!({ "request": { "action": { "action": action } } })
                ),
                Some(WRITE_CAPABILITY),
                "{action}"
            );
        }
        // 読み取り専用 action は `git.v1.read` で送る。payload の中身では緩めない。
        assert_eq!(
            capability(
                "git.v1.read",
                json!({ "request": { "action": { "action": "diff" } } })
            ),
            Some(READ_CAPABILITY)
        );
        // payload が読めない場合も write に倒す。
        assert_eq!(
            capability("git.v1.action", json!({})),
            Some(WRITE_CAPABILITY)
        );
    }
}
