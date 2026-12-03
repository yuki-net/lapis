//! 拡張 dispatch 操作と拡張能力の対応。
//!
//! Host は Git の実装も状態も持たない。Git 拡張が公開する v1 操作だけを、
//! その package が宣言した `workspace.git.read` / `workspace.git.write` の承認に
//! 対応付ける。承認されていない操作は dispatch しない（承認済みコマンド実行）。

pub(crate) const READ_CAPABILITY: &str = protocol_wire::capability::WORKSPACE_GIT_READ;
pub(crate) const WRITE_CAPABILITY: &str = protocol_wire::capability::WORKSPACE_GIT_WRITE;

/// Git 拡張の package identity。Host と Client が同じ拡張を指すために固定する。
pub(crate) const GIT_EXTENSION_ID: &str = "snowfairy.git";

/// worktree の path 解決と破棄の操作名。破棄前の使用中チェックに使う。
pub(crate) const WORKTREE_OPERATION: &str = "git.v1.worktree";
pub(crate) const DISCARD_WORKTREE_OPERATION: &str = "git.v1.discard_worktree";

/// dispatch 操作が必要とする能力。読み取りと書き込みを分ける。
///
/// `git.v1.action` は payload の action を見て read / write を選ぶ。未知の
/// `git.v1.*` は書き込みとして扱う（fail-open にしない）。拡張が新しい操作を
/// 足しても、Host が未分類のまま承認なしで実行することはない。
pub(crate) fn required_capability(
    request: &protocol_wire::HostExtensionDispatchRequest,
) -> Option<&'static str> {
    let payload = serde_json::from_str::<serde_json::Value>(&request.payload)
        .unwrap_or(serde_json::Value::Null);
    match request.operation.as_str() {
        "git.v1.repositories"
        | "git.v1.status"
        | "git.v1.diff"
        | "git.v1.worktrees"
        | "git.v1.worktree" => Some(READ_CAPABILITY),
        "git.v1.action" => Some(if action_is_read_only(&payload) {
            READ_CAPABILITY
        } else {
            WRITE_CAPABILITY
        }),
        "git.v1.create_worktree" | "git.v1.import_file" | "git.v1.discard_worktree" => {
            Some(WRITE_CAPABILITY)
        }
        operation if operation.starts_with("git.v1.") => Some(WRITE_CAPABILITY),
        _ => None,
    }
}

/// `GitAction::is_mutation` と同じ read-only action を payload から判定する。
fn action_is_read_only(payload: &serde_json::Value) -> bool {
    payload
        .get("request")
        .and_then(|request| request.get("action"))
        .and_then(|action| action.get("action"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|action| matches!(action, "diff" | "history" | "branches" | "stashes"))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn capability(operation: &str, payload: Value) -> Option<&'static str> {
        required_capability(&protocol_wire::HostExtensionDispatchRequest {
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
            "git.v1.worktrees",
            "git.v1.worktree",
        ] {
            assert_eq!(capability(operation, json!({})), Some(READ_CAPABILITY));
        }
        for operation in [
            "git.v1.create_worktree",
            "git.v1.import_file",
            "git.v1.discard_worktree",
        ] {
            assert_eq!(capability(operation, json!({})), Some(WRITE_CAPABILITY));
        }
        assert_eq!(
            capability("snowfairy.system.workspace_event", json!({})),
            None
        );
        assert_eq!(capability("echo.v1.echo", json!({})), None);
        // 未知の git.v1.* は読み取りに倒さず、書き込みとして扱う。
        assert_eq!(
            capability("git.v1.unknown", json!({})),
            Some(WRITE_CAPABILITY)
        );
    }

    #[test]
    fn action_capability_depends_on_the_payload() {
        for action in ["diff", "history", "branches", "stashes"] {
            assert_eq!(
                capability(
                    "git.v1.action",
                    json!({ "request": { "action": { "action": action } } })
                ),
                Some(READ_CAPABILITY),
                "{action}"
            );
        }
        for action in ["stage", "commit", "push"] {
            assert_eq!(
                capability(
                    "git.v1.action",
                    json!({ "request": { "action": { "action": action } } })
                ),
                Some(WRITE_CAPABILITY),
                "{action}"
            );
        }
        // payload が読めない場合は write に倒す。
        assert_eq!(
            capability("git.v1.action", json!({})),
            Some(WRITE_CAPABILITY)
        );
    }
}
