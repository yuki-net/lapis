//! git wire 操作を git 拡張への汎用ディスパッチへ橋渡しする実行器 (#446 part 2)。
//!
//! Host は git を実行しない。backend-state の git wire 操作はこの実行器を通り
//! `host.extensions.dispatch` で git 拡張プロセスへ届き、結果の JSON を返す。
//! 拡張の error 文字列は client へそのまま返さず、契約の kind を固定文言へ写す。

use std::sync::{Arc, Weak};

use backend_state::{BackendStateError, GitDispatchContext, GitOperationExecutor};
use client_api::{HostExtensionDispatchRequest, SessionId};
use serde::Deserialize;
use serde_json::Value;

use crate::HostInner;

/// git 拡張が宣言する契約名。導入済み・有効化済みの拡張のうち、この契約と
/// dispatch 契約を宣言したものを git 拡張として扱う。
pub(crate) const GIT_CONTRACT: &str = "lapis.git";
pub(crate) const GIT_CONTRACT_VERSION: &str = "1.0.0";

/// git 拡張が宣言する能力。wire の `workspace.git.read` / `workspace.git.write` が
/// 拡張単位の承認へ写像される (#446 part 3)。読み取り操作と書き込み操作で分ける。
pub(crate) const GIT_READ_CAPABILITY: &str = "workspace.git.read";
pub(crate) const GIT_WRITE_CAPABILITY: &str = "workspace.git.write";
pub(crate) const GIT_CAPABILITY_VERSION: &str = "1.0.0";

/// git.v1.* 操作が必要とする能力。承認されていない操作は dispatch されない。
/// 書き込み操作は「承認済みコマンド実行」として扱う。
pub(crate) fn required_capability(operation: &str) -> Option<&'static str> {
    match operation {
        "git.v1.repositories"
        | "git.v1.status"
        | "git.v1.diff"
        | "git.v1.worktrees"
        | "git.v1.worktree" => Some(GIT_READ_CAPABILITY),
        "git.v1.action"
        | "git.v1.create_worktree"
        | "git.v1.import_file"
        | "git.v1.discard_worktree" => Some(GIT_WRITE_CAPABILITY),
        _ => None,
    }
}

/// dispatch の error payload が契約する kind。client へは固定文言だけを返す。
#[derive(Deserialize)]
struct GitErrorKind {
    kind: String,
}

/// 拡張の error を client に漏らしてよい固定文言へ写す。絶対 path を含めない。
fn safe_git_error(message: &str) -> BackendStateError {
    let kind = serde_json::from_str::<GitErrorKind>(message)
        .ok()
        .map(|parsed| parsed.kind);
    let text = match kind.as_deref() {
        Some("not_repository") => "Git repository not found",
        Some("conflict") => "Git operation conflicts with current state",
        Some("invalid_output") => "Git returned invalid output",
        Some("forbidden") => "Git operation is not approved",
        _ => "Git command failed",
    };
    BackendStateError::Operation(text.to_owned())
}

/// backend-state から注入される git 実行器。git 拡張への dispatch を代行する。
pub(crate) struct GitExtensionExecutor {
    inner: Weak<HostInner>,
    extension_id: String,
}

impl GitExtensionExecutor {
    pub(crate) fn new(inner: Weak<HostInner>, extension_id: String) -> Arc<Self> {
        Arc::new(Self {
            inner,
            extension_id,
        })
    }
}

impl GitOperationExecutor for GitExtensionExecutor {
    fn dispatch(
        &self,
        context: &GitDispatchContext,
        operation: &str,
        payload: Value,
    ) -> Result<Value, BackendStateError> {
        let inner = self.inner.upgrade().ok_or(BackendStateError::Unsupported)?;
        let session =
            SessionId::try_new(&context.session).map_err(|_| BackendStateError::WorkspaceDenied)?;
        let request = HostExtensionDispatchRequest {
            id: self.extension_id.clone(),
            operation: operation.to_owned(),
            payload: payload.to_string(),
        };
        let response = inner
            .dispatch_extension(&request, &session, &context.workspace)
            .map_err(|message| safe_git_error(&message))?;
        serde_json::from_str(&response.result)
            .map_err(|_| BackendStateError::Operation("Git returned invalid output".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_error_kinds_map_to_fixed_safe_messages() {
        let cases = [
            (r#"{"kind":"not_repository"}"#, "Git repository not found"),
            (
                r#"{"kind":"conflict"}"#,
                "Git operation conflicts with current state",
            ),
            (
                r#"{"kind":"invalid_output"}"#,
                "Git returned invalid output",
            ),
            (r#"{"kind":"forbidden"}"#, "Git operation is not approved"),
            ("/secret/path not a git repository", "Git command failed"),
            ("not json at all", "Git command failed"),
        ];
        for (message, expected) in cases {
            let BackendStateError::Operation(text) = safe_git_error(message) else {
                panic!("expected safe operation failure");
            };
            assert_eq!(text, expected);
            assert!(!text.contains("/secret/path"));
        }
    }

    #[test]
    fn git_operations_map_to_read_or_write_capability() {
        // 読み取り操作は workspace.git.read、書き込み操作は workspace.git.write。
        for operation in [
            "git.v1.repositories",
            "git.v1.status",
            "git.v1.diff",
            "git.v1.worktrees",
            "git.v1.worktree",
        ] {
            assert_eq!(required_capability(operation), Some(GIT_READ_CAPABILITY));
        }
        for operation in [
            "git.v1.action",
            "git.v1.create_worktree",
            "git.v1.import_file",
            "git.v1.discard_worktree",
        ] {
            assert_eq!(required_capability(operation), Some(GIT_WRITE_CAPABILITY));
        }
        // git.v1 以外（lapis.system.* など）は能力を要求しない。
        assert_eq!(required_capability("lapis.system.workspace_event"), None);
        assert_eq!(required_capability("echo.v1.echo"), None);
    }
}
