//! 汎用拡張 dispatch と Worktree path 解決の Host 側経路。

use std::path::{Path, PathBuf};

use backend_state::BackendService;

use crate::BackendHost;

/// 破棄対象 path の予約。dispatch が成功・失敗・早期 return のどれでも Drop で解く。
pub(crate) struct WorktreeRemovalGuard {
    pub(crate) service: BackendService,
    pub(crate) root: PathBuf,
}

impl Drop for WorktreeRemovalGuard {
    fn drop(&mut self) {
        self.service.release_worktree_removal(&self.root);
    }
}

/// Git 拡張が返す worktree。Host は git の型に依存せず、必要な項目だけを読む。
#[derive(serde::Deserialize)]
struct WorktreeReply {
    task_id: String,
    repository_root: PathBuf,
    path: PathBuf,
    state: WorktreeState,
}

#[derive(serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum WorktreeState {
    Active,
    Conflict,
    Integrated,
    Discarded,
}

/// 拡張の自己申告を検証する。要求した ID・Workspace の repository・未破棄を確認する。
fn validate_worktree(
    reply: WorktreeReply,
    worktree_id: &str,
    workspace_root: &Path,
) -> Result<PathBuf, String> {
    if reply.task_id != worktree_id {
        return Err("Git 拡張が要求と別の worktree を返しました".into());
    }
    if reply.state == WorktreeState::Discarded {
        return Err("Worktreeは削除されています".into());
    }
    let repository_root = reply
        .repository_root
        .canonicalize()
        .map_err(|_| "Git 拡張の worktree path が不正です".to_owned())?;
    let workspace_root = workspace_root
        .canonicalize()
        .map_err(|_| "workspace not registered".to_owned())?;
    if repository_root != workspace_root {
        return Err("Git 拡張が Workspace 外の worktree を返しました".into());
    }
    // worktree の実体は Workspace の外（Host のデータディレクトリ配下）に作られるため、
    // Workspace root を prefix にはできない。Host が確かめられるのは、拡張の自己申告が
    // 実在するディレクトリで、Workspace そのものではないことまで。
    let path = reply
        .path
        .canonicalize()
        .map_err(|_| "Git 拡張の worktree path が不正です".to_owned())?;
    if !path.is_dir() {
        return Err("Git 拡張の worktree path がディレクトリではありません".into());
    }
    if path == workspace_root {
        return Err("Git 拡張が Workspace そのものを worktree として返しました".into());
    }
    Ok(path)
}

impl crate::HostInner {
    /// worktree ID から検証済みの作業ディレクトリを解決する Host 側の唯一の経路。
    ///
    /// path 解決は Host 内部の処理なので、dispatch の read 承認には依存させない。
    pub(crate) fn resolve_worktree(
        &self,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
        worktree_id: &str,
    ) -> Result<PathBuf, String> {
        let id = self
            .git_extension
            .clone()
            .ok_or("Git 拡張が有効になっていません")?;
        let request = client_api::HostExtensionDispatchRequest {
            id,
            operation: crate::extension_capabilities::WORKTREE_OPERATION.to_owned(),
            payload: serde_json::json!({ "worktree_id": worktree_id }).to_string(),
        };
        let response =
            self.dispatch_extension_with_approval(&request, session, workspace, false)?;
        let reply = serde_json::from_str::<serde_json::Value>(&response.result)
            .ok()
            .and_then(|value| value.get("worktree").cloned())
            .and_then(|worktree| serde_json::from_value::<WorktreeReply>(worktree).ok())
            .ok_or_else(|| "Git 拡張の応答が不正です".to_owned())?;
        let workspace_root = self
            .workspace_root(workspace)
            .ok_or_else(|| "workspace not registered".to_owned())?;
        validate_worktree(reply, worktree_id, &workspace_root)
    }

    /// 呼び出し元の認可は transport が行う。実行中の契約宣言を必ず確認する。
    pub(crate) fn dispatch_extension(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
    ) -> Result<client_api::HostExtensionDispatchResponse, String> {
        self.dispatch_extension_with_approval(request, session, workspace, true)
    }

    /// `enforce_approval` を false にできるのは Host 内部の worktree path 解決だけ。
    pub(crate) fn dispatch_extension_with_approval(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
        enforce_approval: bool,
    ) -> Result<client_api::HostExtensionDispatchResponse, String> {
        let request = self.workspace_dispatch_request(request, workspace)?;
        if request
            .operation
            .starts_with(extension_runtime::SYSTEM_OPERATION_PREFIX)
        {
            return Err("reserved extension operation".into());
        }
        if !self.extensions.declares_dispatch(&request.id)? {
            return Err("拡張が dispatch 契約を宣言していません".into());
        }
        // git 拡張への git.v1.* 操作は拡張単位の能力承認を要する (#446 part 3)。
        // 承認済みの書き込み操作だけを「承認済みコマンド実行」として扱う。
        if enforce_approval
            && let Some(capability) = crate::extension_capabilities::required_capability(&request)
            && !self
                .extensions
                .operation_capability_granted(&request.id, capability)?
        {
            return Err(serde_json::json!({
                "kind": "forbidden",
                "message": format!("{capability} is not approved for {}", request.id),
            })
            .to_string());
        }
        // worktree 破棄は、Host が他 Session の未保存 Document と PTY を確認してから
        // 拡張へ渡す。予約は dispatch の完了（早期 return を含む）で必ず解く。
        let _reserved = self.reserve_worktree_discard(&request, session, workspace)?;
        let host = self
            .extension_host
            .as_ref()
            .ok_or("拡張ホストが停止しています")?;
        let context = extension_runtime::InvocationContext {
            session: session.as_str().to_owned(),
            workspace: workspace.as_str().to_owned(),
        };
        let result = host
            .dispatch_with_context(&request.id, &request.operation, &request.payload, &context)
            .map_err(|message| public_git_error(&request, message))?;
        // Client の open_worktree を含む全経路で、拡張が返した path を Host が検証する。
        let result = self.validate_worktree_dispatch(&request, workspace, result)?;
        Ok(client_api::HostExtensionDispatchResponse {
            id: request.id.clone(),
            operation: request.operation.clone(),
            result,
        })
    }

    /// Workspace の権威から root と workspace_id を付け、Client の値を上書きする。
    /// Workspace を解決できない、または payload が object でない場合は拡張へ渡さない。
    fn workspace_dispatch_request(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        workspace: &client_api::WorkspaceId,
    ) -> Result<client_api::HostExtensionDispatchRequest, String> {
        let root = self
            .workspace_root(workspace)
            .ok_or_else(|| "workspace not registered".to_owned())?;
        let mut payload = serde_json::from_str::<serde_json::Value>(&request.payload)
            .map_err(|_| "invalid extension payload".to_owned())?;
        let fields = payload
            .as_object_mut()
            .ok_or_else(|| "invalid extension payload".to_owned())?;
        fields.insert("workspace_id".into(), workspace.as_str().into());
        fields.insert("root".into(), root.to_string_lossy().into_owned().into());
        Ok(client_api::HostExtensionDispatchRequest {
            id: request.id.clone(),
            operation: request.operation.clone(),
            payload: payload.to_string(),
        })
    }

    fn workspace_root(&self, workspace: &client_api::WorkspaceId) -> Option<PathBuf> {
        self.workspaces
            .lock()
            .ok()?
            .iter()
            .find(|(_, id)| *id == workspace)
            .map(|(root, _)| root.clone())
    }

    /// `git.v1.worktree` の応答を、呼び出し元を問わず Host で検証する。
    fn validate_worktree_dispatch(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        workspace: &client_api::WorkspaceId,
        result: String,
    ) -> Result<String, String> {
        if request.operation != crate::extension_capabilities::WORKTREE_OPERATION {
            return Ok(result);
        }
        let worktree_id = serde_json::from_str::<serde_json::Value>(&request.payload)
            .ok()
            .and_then(|value| value.get("worktree_id")?.as_str().map(str::to_owned))
            .ok_or_else(|| "invalid worktree payload".to_owned())?;
        let mut response = serde_json::from_str::<serde_json::Value>(&result)
            .map_err(|_| "Git 拡張の応答が不正です".to_owned())?;
        let reply = response
            .get("worktree")
            .cloned()
            .and_then(|worktree| serde_json::from_value::<WorktreeReply>(worktree).ok())
            .ok_or_else(|| "Git 拡張の応答が不正です".to_owned())?;
        let workspace_root = self
            .workspace_root(workspace)
            .ok_or_else(|| "workspace not registered".to_owned())?;
        let path = validate_worktree(reply, &worktree_id, &workspace_root)?;
        // Host が検証した canonical path を Client に返し、検証前の path を使わせない。
        if let Some(worktree) = response
            .get_mut("worktree")
            .and_then(serde_json::Value::as_object_mut)
        {
            worktree.insert("path".into(), path.to_string_lossy().into_owned().into());
        }
        Ok(response.to_string())
    }

    /// worktree 破棄の前に、対象 path が使われていないことを Host が確認する。
    /// path の解決は Host 内部で行い、拡張の read 承認には依存させない。
    fn reserve_worktree_discard(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
    ) -> Result<Option<WorktreeRemovalGuard>, String> {
        if request.operation != crate::extension_capabilities::DISCARD_WORKTREE_OPERATION {
            return Ok(None);
        }
        let worktree_id = serde_json::from_str::<serde_json::Value>(&request.payload)
            .ok()
            .and_then(|value| value.get("worktree_id")?.as_str().map(str::to_owned))
            .ok_or_else(|| "invalid worktree payload".to_owned())?;
        let root = self.resolve_worktree(session, workspace, &worktree_id)?;
        self.service
            .reserve_worktree_removal(root.clone())
            .map_err(|error| error.to_string())?;
        Ok(Some(WorktreeRemovalGuard {
            service: self.service.clone(),
            root,
        }))
    }
}

/// Git 拡張のエラー詳細を Client へ出さず、kind から固定文言へ写す。
///
/// 詳細（絶対 path や git の出力）は Host のログだけに残す。
fn public_git_error(request: &client_api::HostExtensionDispatchRequest, message: String) -> String {
    if !request.operation.starts_with("git.v1.") {
        return message;
    }
    eprintln!("Git 拡張のエラー ({}): {message}", request.operation);
    let kind = serde_json::from_str::<serde_json::Value>(&message)
        .ok()
        .and_then(|value| value.get("kind")?.as_str().map(str::to_owned));
    match kind.as_deref() {
        Some("not_repository") => "Git リポジトリではありません",
        Some("conflict") => "Git の操作が競合しています",
        Some("invalid_output") => "Git 拡張の応答が不正です",
        Some("forbidden") => "Git 操作が許可されていません",
        _ => "Git 操作に失敗しました",
    }
    .to_owned()
}

impl BackendHost {
    /// 検証済み Worktree の作業ディレクトリを返す。
    ///
    /// 呼び出し元の認可は transport が行う。返す path は Git 拡張の自己申告ではなく、
    /// Host が task ID・repository root・破棄状態を検証した値。
    pub fn worktree_path(
        &self,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
        worktree: &editor_core::TaskId,
    ) -> Result<PathBuf, String> {
        self.inner
            .resolve_worktree(session, workspace, worktree.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(root: &Path, state: WorktreeState) -> WorktreeReply {
        WorktreeReply {
            task_id: "task-1".to_owned(),
            repository_root: root.to_owned(),
            path: root.join("worktree"),
            state,
        }
    }

    #[test]
    fn resolver_rejects_forged_worktree_replies() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let other = directory.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let worktree = root.join("worktree");
        std::fs::create_dir_all(&worktree).unwrap();

        assert_eq!(
            validate_worktree(reply(&root, WorktreeState::Active), "task-1", &root).unwrap(),
            worktree.canonicalize().unwrap()
        );

        // 要求した ID と違う worktree は受け入れない。
        assert!(validate_worktree(reply(&root, WorktreeState::Active), "task-2", &root).is_err());

        // repository root が Workspace の外なら受け入れない。
        assert!(validate_worktree(reply(&other, WorktreeState::Active), "task-1", &root).is_err());

        // 破棄済みの worktree は path を返さない。
        assert!(
            validate_worktree(reply(&root, WorktreeState::Discarded), "task-1", &root).is_err()
        );

        // 実在しない path は受け入れない。
        let mut missing = reply(&root, WorktreeState::Active);
        missing.path = root.join("missing");
        assert!(validate_worktree(missing, "task-1", &root).is_err());

        // Workspace そのものを worktree として返すことはできない。
        let mut same = reply(&root, WorktreeState::Active);
        same.path = root.clone();
        assert!(validate_worktree(same, "task-1", &root).is_err());
    }

    #[test]
    fn git_errors_are_reduced_to_fixed_messages() {
        let request = client_api::HostExtensionDispatchRequest {
            id: "lapis.git".to_owned(),
            operation: "git.v1.status".to_owned(),
            payload: "{}".to_owned(),
        };
        let message =
            serde_json::json!({"kind": "io", "message": "fatal: /secret/repo"}).to_string();
        let public = public_git_error(&request, message);
        assert_eq!(public, "Git 操作に失敗しました");
        assert!(!public.contains("/secret"));

        let other = client_api::HostExtensionDispatchRequest {
            id: "dev.example".to_owned(),
            operation: "inspect".to_owned(),
            payload: "{}".to_owned(),
        };
        assert_eq!(
            public_git_error(&other, "other detail".to_owned()),
            "other detail"
        );
    }
}
