//! 汎用拡張 dispatch と、拡張が宣言した resource の path 解決。
//!
//! Host は拡張の操作名・DTO を持たない。能力の対応と resource の予約は package の
//! 宣言から読み、path の解決は `snowfairy.extension.paths` 契約だけを使う。

use std::path::{Path, PathBuf};

use host_runtime::BackendService;
use protocol_types::extension_paths::{RESOLVE_OPERATION, ResolveRequest, ResolveResponse};

use crate::BackendHost;

/// 破棄対象 path の予約。dispatch が成功・失敗・早期 return のどれでも Drop で解く。
pub(crate) struct ResourceRemovalGuard {
    pub(crate) service: BackendService,
    pub(crate) root: PathBuf,
}

impl Drop for ResourceRemovalGuard {
    fn drop(&mut self) {
        self.service.release_worktree_removal(&self.root);
    }
}

/// 拡張の自己申告を検証する。repository root が Workspace と一致し、実在する
/// ディレクトリで、破棄済みでないことを確認する。
fn validate_resolved_path(
    response: ResolveResponse,
    resource_id: &str,
    workspace_root: &Path,
) -> Result<PathBuf, String> {
    if response.discarded {
        return Err(format!("resource {resource_id} は破棄されています"));
    }
    let repository_root = PathBuf::from(&response.repository_root)
        .canonicalize()
        .map_err(|_| "拡張の resource path が不正です".to_owned())?;
    let workspace_root = workspace_root
        .canonicalize()
        .map_err(|_| "workspace not registered".to_owned())?;
    if repository_root != workspace_root {
        return Err("拡張が Workspace 外の resource を返しました".into());
    }
    // resource の実体は Workspace の外（Host のデータディレクトリ配下）に作られるため、
    // Workspace root を prefix にはできない。Host が確かめられるのは、拡張の自己申告が
    // 実在するディレクトリで、Workspace そのものではないことまで。
    let path = PathBuf::from(&response.path)
        .canonicalize()
        .map_err(|_| "拡張の resource path が不正です".to_owned())?;
    if !path.is_dir() {
        return Err("拡張の resource path がディレクトリではありません".into());
    }
    if path == workspace_root {
        return Err("拡張が Workspace そのものを resource として返しました".into());
    }
    Ok(path)
}

impl crate::HostInner {
    /// resource ID から検証済みの作業ディレクトリを解決する Host 側の唯一の経路。
    ///
    /// path 解決は Host 内部の処理なので、dispatch の read 承認には依存させない。
    pub(crate) fn resolve_resource_path(
        &self,
        session: &protocol_wire::SessionId,
        workspace: &protocol_wire::WorkspaceId,
        resource_id: &str,
    ) -> Result<PathBuf, String> {
        let id = self
            .path_resolver
            .clone()
            .ok_or("path を解決できる拡張がありません")?;
        let request = protocol_wire::HostExtensionDispatchRequest {
            id,
            operation: RESOLVE_OPERATION.to_owned(),
            payload: serde_json::to_string(&ResolveRequest {
                resource_id: resource_id.to_owned(),
            })
            .map_err(|error| error.to_string())?,
        };
        let response =
            self.dispatch_extension_with_approval(&request, session, workspace, false)?;
        let resolved = serde_json::from_str::<ResolveResponse>(&response.result)
            .map_err(|_| "拡張の resource 応答が不正です".to_owned())?;
        let workspace_root = self
            .workspace_root(workspace)
            .ok_or_else(|| "workspace not registered".to_owned())?;
        validate_resolved_path(resolved, resource_id, &workspace_root)
    }

    /// 呼び出し元の認可は transport が行う。実行中の契約宣言を必ず確認する。
    pub(crate) fn dispatch_extension(
        &self,
        request: &protocol_wire::HostExtensionDispatchRequest,
        session: &protocol_wire::SessionId,
        workspace: &protocol_wire::WorkspaceId,
    ) -> Result<protocol_wire::HostExtensionDispatchResponse, String> {
        self.dispatch_extension_with_approval(request, session, workspace, true)
    }

    /// `enforce_approval` を false にできるのは Host 内部の path 解決だけ。
    pub(crate) fn dispatch_extension_with_approval(
        &self,
        request: &protocol_wire::HostExtensionDispatchRequest,
        session: &protocol_wire::SessionId,
        workspace: &protocol_wire::WorkspaceId,
        enforce_approval: bool,
    ) -> Result<protocol_wire::HostExtensionDispatchResponse, String> {
        let request = self.workspace_dispatch_request(request, workspace)?;
        if request
            .operation
            .starts_with(host_extension_runtime::SYSTEM_OPERATION_PREFIX)
        {
            return Err("reserved extension operation".into());
        }
        if !self.extensions.declares_dispatch(&request.id)? {
            return Err("拡張が dispatch 契約を宣言していません".into());
        }
        // 操作の能力は package の宣言から読む。承認済みの操作だけを
        // 「承認済みコマンド実行」として扱う。
        if enforce_approval
            && let Some(capability) = self.extensions.required_capability(&request)?
            && !self
                .extensions
                .operation_capability_granted(&request.id, &capability)?
        {
            return Err(serde_json::json!({
                "kind": "forbidden",
                "message": format!("{capability} is not approved for {}", request.id),
            })
            .to_string());
        }
        // 宣言された resource 破棄は、Host が他 Session の未保存 Document と PTY を
        // 確認してから拡張へ渡す。予約は dispatch の完了（早期 return を含む）で必ず解く。
        // path 解決そのものは Host 内部の操作であり、resource の予約対象にしない。
        // resolver が resolve を resource_fields に宣言すると無限再帰になる。
        let _reserved = if request.operation == RESOLVE_OPERATION {
            None
        } else {
            self.reserve_resource_removal(&request, session, workspace)?
        };
        let host = self
            .extension_host
            .as_ref()
            .ok_or("拡張ホストが停止しています")?;
        let context = host_extension_runtime::InvocationContext {
            session: session.as_str().to_owned(),
            workspace: workspace.as_str().to_owned(),
        };
        let result = host.dispatch_with_context(
            &request.id,
            &request.operation,
            &request.payload,
            &context,
        )?;
        Ok(protocol_wire::HostExtensionDispatchResponse {
            id: request.id.clone(),
            operation: request.operation.clone(),
            result,
        })
    }

    /// Workspace の権威から root と workspace_id を付け、Client の値を上書きする。
    /// Workspace を解決できない、または payload が object でない場合は拡張へ渡さない。
    fn workspace_dispatch_request(
        &self,
        request: &protocol_wire::HostExtensionDispatchRequest,
        workspace: &protocol_wire::WorkspaceId,
    ) -> Result<protocol_wire::HostExtensionDispatchRequest, String> {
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
        Ok(protocol_wire::HostExtensionDispatchRequest {
            id: request.id.clone(),
            operation: request.operation.clone(),
            payload: payload.to_string(),
        })
    }

    fn workspace_root(&self, workspace: &protocol_wire::WorkspaceId) -> Option<PathBuf> {
        self.workspaces
            .lock()
            .ok()?
            .iter()
            .find(|(_, id)| *id == workspace)
            .map(|(root, _)| root.clone())
    }

    /// 宣言された resource 破棄の前に、対象 path が使われていないことを Host が確認する。
    /// path の解決は Host 内部で行い、拡張の read 承認には依存させない。
    fn reserve_resource_removal(
        &self,
        request: &protocol_wire::HostExtensionDispatchRequest,
        session: &protocol_wire::SessionId,
        workspace: &protocol_wire::WorkspaceId,
    ) -> Result<Option<ResourceRemovalGuard>, String> {
        let Some(resource_id) =
            self.extensions
                .resource_id(&request.id, &request.operation, &request.payload)?
        else {
            return Ok(None);
        };
        // path は破棄する package 自身に解決させる。別 package の resolver に問い合わせると、
        // 同じ resource ID が別の path を指し、使用中確認が削除対象からずれる。
        if self.path_resolver.as_deref() != Some(request.id.as_str()) {
            return Err("resource を破棄する拡張が path を解決できません".to_owned());
        }
        let root = self.resolve_resource_path(session, workspace, &resource_id)?;
        self.service
            .reserve_worktree_removal(root.clone())
            .map_err(|error| error.to_string())?;
        Ok(Some(ResourceRemovalGuard {
            service: self.service.clone(),
            root,
        }))
    }
}

impl BackendHost {
    /// 検証済み resource の作業ディレクトリを返す。
    ///
    /// 呼び出し元の認可は transport が行う。返す path は拡張の自己申告ではなく、
    /// Host が契約 `snowfairy.extension.paths` で検証した値。
    pub fn worktree_path(
        &self,
        session: &protocol_wire::SessionId,
        workspace: &protocol_wire::WorkspaceId,
        worktree: &protocol_types::editor_core::TaskId,
    ) -> Result<PathBuf, String> {
        self.inner
            .resolve_resource_path(session, workspace, worktree.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(root: &Path, path: PathBuf, discarded: bool) -> ResolveResponse {
        ResolveResponse {
            repository_root: root.to_string_lossy().into_owned(),
            path: path.to_string_lossy().into_owned(),
            discarded,
        }
    }

    #[test]
    fn resolver_rejects_forged_responses() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let other = directory.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let resource = root.join("worktree");
        std::fs::create_dir_all(&resource).unwrap();

        assert_eq!(
            validate_resolved_path(response(&root, resource.clone(), false), "r-1", &root).unwrap(),
            resource.canonicalize().unwrap()
        );

        // repository root が Workspace の外なら受け入れない。
        assert!(
            validate_resolved_path(response(&other, resource.clone(), false), "r-1", &root)
                .is_err()
        );

        // 破棄済みの resource は path を返さない。
        assert!(
            validate_resolved_path(response(&root, resource.clone(), true), "r-1", &root).is_err()
        );

        // 実在しない path は受け入れない。
        assert!(
            validate_resolved_path(response(&root, root.join("missing"), false), "r-1", &root)
                .is_err()
        );

        // Workspace そのものを resource として返すことはできない。
        assert!(
            validate_resolved_path(response(&root, root.clone(), false), "r-1", &root).is_err()
        );
    }
}
