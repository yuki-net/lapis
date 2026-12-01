//! 汎用拡張 dispatch と Worktree path 解決の Host 側経路。

use std::path::PathBuf;

use crate::BackendHost;

impl BackendHost {
    /// Workspace に属する dispatch payload へ root と workspace_id を付ける。
    ///
    /// Git 拡張は Host の絶対 root を受け取り、Client から届く相対 path と
    /// worktree ID を自分で解決する。Client は Host の path を知らない。
    pub(crate) fn workspace_dispatch_request(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        workspace: &client_api::WorkspaceId,
    ) -> client_api::HostExtensionDispatchRequest {
        let Some(root) = self.workspace_root(workspace) else {
            return request.clone();
        };
        let Ok(mut payload) = serde_json::from_str::<serde_json::Value>(&request.payload) else {
            return request.clone();
        };
        let Some(fields) = payload.as_object_mut() else {
            return request.clone();
        };
        fields
            .entry("workspace_id")
            .or_insert_with(|| workspace.as_str().into());
        fields
            .entry("root")
            .or_insert_with(|| root.to_string_lossy().into_owned().into());
        client_api::HostExtensionDispatchRequest {
            id: request.id.clone(),
            operation: request.operation.clone(),
            payload: payload.to_string(),
        }
    }

    /// 検証済み Worktree の作業ディレクトリを git 拡張へ問い合わせる。
    ///
    /// 呼び出し元の認可と worktree ID の検証は transport が行う。
    pub fn worktree_path(
        &self,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
        worktree: &editor_core::TaskId,
    ) -> Result<PathBuf, String> {
        let id = self
            .inner
            .git_extension
            .clone()
            .ok_or("Git 拡張が有効になっていません")?;
        let request = client_api::HostExtensionDispatchRequest {
            id,
            operation: "git.v1.worktree".to_owned(),
            payload: serde_json::json!({ "worktree_id": worktree.as_str() }).to_string(),
        };
        let response = self.dispatch_extension(&request, session, workspace)?;
        let value: serde_json::Value = serde_json::from_str(&response.result)
            .map_err(|_| "Git 拡張の応答が不正です".to_owned())?;
        let path = value
            .get("worktree")
            .and_then(|worktree| worktree.get("path"))
            .and_then(|path| path.as_str())
            .ok_or_else(|| "Git 拡張の応答が不正です".to_owned())?;
        Ok(PathBuf::from(path))
    }
}
