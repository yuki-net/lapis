//! git wire 操作を拡張ディスパッチへ翻訳する層 (#446 part 2)。
//!
//! Host は git を実行しない。`workspace.execute` の git 操作はここで
//! `git.v1.*` の拡張ディスパッチ呼び出しへ変換され、実行は git 拡張が行う。
//! 拡張が返した結果の検証（相対 path への正規化・Workspace 外の拒否）は
//! 従来どおり Host が行い、拡張の結果をそのまま信用しない。

use super::*;

/// 拡張ディスパッチの呼び出し文脈。session / workspace は Host が検証済みの値。
pub struct GitDispatchContext {
    pub session: String,
    pub workspace: client_api::WorkspaceId,
}

/// git wire 操作の実行器。実装は Host app が注入し、`host.extensions.dispatch`
/// 経由で git 拡張プロセスへ届く。payload / result は拡張契約の JSON。
pub trait GitOperationExecutor: Send + Sync {
    fn dispatch(
        &self,
        context: &GitDispatchContext,
        operation: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, BackendStateError>;
}

/// git 拡張へ送る dispatch の操作名。
pub(crate) const OP_REPOSITORIES: &str = "git.v1.repositories";
pub(crate) const OP_STATUS: &str = "git.v1.status";
pub(crate) const OP_DIFF: &str = "git.v1.diff";
pub(crate) const OP_ACTION: &str = "git.v1.action";
pub(crate) const OP_WORKTREES: &str = "git.v1.worktrees";
pub(crate) const OP_WORKTREE: &str = "git.v1.worktree";
pub(crate) const OP_CREATE_WORKTREE: &str = "git.v1.create_worktree";
pub(crate) const OP_IMPORT_FILE: &str = "git.v1.import_file";
pub(crate) const OP_DISCARD_WORKTREE: &str = "git.v1.discard_worktree";

fn path_json(path: &Path) -> Result<serde_json::Value, BackendStateError> {
    Ok(path
        .to_str()
        .ok_or(BackendStateError::WorkspaceDenied)?
        .into())
}

/// 拡張が返した相対 path を検証する。絶対 path や範囲外表現は拒否する。
fn require_relative(text: &str) -> Result<(), BackendStateError> {
    let parsed =
        WorkspaceRelativePath::parse(text).map_err(|_| BackendStateError::WorkspaceDenied)?;
    if parsed.as_str() != text {
        return Err(BackendStateError::WorkspaceDenied);
    }
    Ok(())
}

/// 拡張が返した GitSnapshot を検証する。内部の絶対 path を wire へ出さない。
fn validate_snapshot(
    snapshot: &GitSnapshot,
    workspace_id: &WorkspaceId,
    worktree: Option<&TaskId>,
) -> Result<(), BackendStateError> {
    if &snapshot.workspace_id != workspace_id || snapshot.worktree_id.as_ref() != worktree {
        return Err(BackendStateError::WorkspaceDenied);
    }
    for file in &snapshot.files {
        require_relative(&file.path)?;
        if let Some(old_path) = &file.old_path {
            require_relative(old_path)?;
        }
    }
    Ok(())
}

fn invalid_result() -> BackendStateError {
    BackendStateError::Operation("Git returned invalid output".to_owned())
}

/// 拡張が返した repository_root が要求した directory と一致することを検証する。
/// ネストした Workspace から親 repository が見える構成は拒否する。
fn require_repository_root(
    result: &serde_json::Value,
    directory: &Path,
) -> Result<(), BackendStateError> {
    let root = result
        .get("repository_root")
        .and_then(|value| value.as_str())
        .map(PathBuf::from)
        .ok_or_else(invalid_result)?;
    if !path_matches(&root, directory) {
        return Err(BackendStateError::WorkspaceDenied);
    }
    Ok(())
}

impl WorkspaceOperations {
    pub(super) fn git(&self) -> Result<&Arc<dyn GitOperationExecutor>, BackendStateError> {
        self.git.as_ref().ok_or(BackendStateError::Unsupported)
    }

    /// git 拡張へ dispatch する。payload には workspace_id と Host が解決した
    /// root を付ける（client wire には絶対 path を出さないが、拡張への
    /// host 内部チャネルには実行ディレクトリを渡す）。
    fn dispatch_git(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        operation: &str,
        mut fields: serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Value, BackendStateError> {
        fields.insert("workspace_id".into(), context.workspace.as_str().into());
        fields.insert("root".into(), path_json(root)?);
        self.git()?
            .dispatch(context, operation, serde_json::Value::Object(fields))
    }

    fn parse<T: serde::de::DeserializeOwned>(
        result: serde_json::Value,
        field: &str,
    ) -> Result<T, BackendStateError> {
        let Some(value) = result.get(field) else {
            return Err(invalid_result());
        };
        serde_json::from_value(value.clone()).map_err(|_| invalid_result())
    }

    pub(super) fn git_repositories(
        &self,
        context: &GitDispatchContext,
        root: &Path,
    ) -> Result<Outcome, BackendStateError> {
        let result = self.dispatch_git(context, root, OP_REPOSITORIES, Default::default())?;
        let repositories: Vec<client_api::git::GitRepositorySnapshot> =
            Self::parse(result, "repositories")?;
        let mut validated = Vec::new();
        for repository in repositories {
            // id が Workspace 内へ解決できることを Host 側で検証する。
            self.repository_directory(root, &repository.id)?;
            let expected = match &repository.path {
                None => "root".to_owned(),
                Some(path) => {
                    require_relative(path)?;
                    format!("path:{path}")
                }
            };
            if repository.id != expected {
                return Err(BackendStateError::WorkspaceDenied);
            }
            validated.push(repository);
        }
        Ok(Outcome::GitRepositories(validated))
    }

    pub(super) fn git_status(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        directory: &Path,
        worktree: Option<&TaskId>,
    ) -> Result<GitSnapshot, BackendStateError> {
        let mut fields = serde_json::Map::new();
        fields.insert("directory".into(), path_json(directory)?);
        if let Some(worktree) = worktree {
            fields.insert("worktree_id".into(), worktree.as_str().into());
        }
        let result = self.dispatch_git(context, root, OP_STATUS, fields)?;
        require_repository_root(&result, directory)?;
        let snapshot: GitSnapshot = Self::parse(result, "snapshot")?;
        validate_snapshot(&snapshot, &self.workspace_id, worktree)?;
        Ok(snapshot)
    }

    pub(super) fn git_diff(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        directory: &Path,
        path: &WorkspaceRelativePath,
    ) -> Result<Outcome, BackendStateError> {
        crate::WorkspacePathResolver::new(directory.to_owned())?.resolve_scoped_path(path)?;
        let mut fields = serde_json::Map::new();
        fields.insert("directory".into(), path_json(directory)?);
        fields.insert("path".into(), path.as_str().into());
        let result = self.dispatch_git(context, root, OP_DIFF, fields)?;
        require_repository_root(&result, directory)?;
        let diff: GitDiffSnapshot = Self::parse(result, "diff")?;
        require_relative(&diff.path)?;
        Ok(Outcome::GitDiff(diff))
    }

    pub(super) fn git_action(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        directory: &Path,
        request: client_api::git::GitActionRequest,
    ) -> Result<Outcome, BackendStateError> {
        if let Some(path) = request.action.path() {
            let path = WorkspaceRelativePath::parse(path)
                .map_err(|_| BackendStateError::WorkspaceDenied)?;
            crate::WorkspacePathResolver::new(directory.to_owned())?.resolve_scoped_path(&path)?;
        }
        let mut fields = serde_json::Map::new();
        fields.insert("directory".into(), path_json(directory)?);
        fields.insert(
            "request".into(),
            serde_json::to_value(&request).map_err(|_| invalid_result())?,
        );
        let result = self.dispatch_git(context, root, OP_ACTION, fields)?;
        require_repository_root(&result, directory)?;
        let action: client_api::git::GitActionResult = Self::parse(result, "result")?;
        Ok(Outcome::GitAction(action))
    }

    /// worktree ID から実行ディレクトリを得る。拡張の結果も Host が検証する。
    pub(crate) fn worktree(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        id: &TaskId,
    ) -> Result<client_api::git::TaskWorktree, BackendStateError> {
        require_safe_id(id.as_str())?;
        let mut fields = serde_json::Map::new();
        fields.insert("worktree_id".into(), id.as_str().into());
        let result = self.dispatch_git(context, root, OP_WORKTREE, fields)?;
        let tree: client_api::git::TaskWorktree = Self::parse(result, "worktree")?;
        if tree.task_id != *id || !path_matches(&tree.repository_root, root) {
            return Err(BackendStateError::WorkspaceDenied);
        }
        require_safe_id(tree.task_id.as_str())?;
        Ok(tree)
    }

    pub(super) fn worktree_directory(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        worktree: Option<&TaskId>,
    ) -> Result<PathBuf, BackendStateError> {
        match worktree {
            Some(id) => Ok(self.worktree(context, root, id)?.path),
            None => Ok(root.to_owned()),
        }
    }

    pub(super) fn git_worktrees(
        &self,
        context: &GitDispatchContext,
        root: &Path,
    ) -> Result<Outcome, BackendStateError> {
        let result = self.dispatch_git(context, root, OP_WORKTREES, Default::default())?;
        require_repository_root(&result, root)?;
        let trees: Vec<client_api::git::TaskWorktree> = Self::parse(result, "worktrees")?;
        let snapshots = trees
            .into_iter()
            .filter(|tree| path_matches(&tree.repository_root, root))
            .map(|tree| self.tree_snapshot(tree, root))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Outcome::Worktrees(snapshots))
    }

    pub(super) fn create_worktree(
        &self,
        context: &GitDispatchContext,
        root: &Path,
    ) -> Result<Outcome, BackendStateError> {
        let result = self.dispatch_git(context, root, OP_WORKTREES, Default::default())?;
        require_repository_root(&result, root)?;
        let trees: Vec<client_api::git::TaskWorktree> = Self::parse(result, "worktrees")?;
        let trees: Vec<_> = trees
            .into_iter()
            .filter(|tree| path_matches(&tree.repository_root, root))
            .collect();
        let id = allocate_worktree_id(&trees)?;
        let mut fields = serde_json::Map::new();
        fields.insert("worktree_id".into(), id.as_str().into());
        let result = self.dispatch_git(context, root, OP_CREATE_WORKTREE, fields)?;
        require_repository_root(&result, root)?;
        let tree: client_api::git::TaskWorktree = Self::parse(result, "worktree")?;
        if tree.task_id != id {
            return Err(BackendStateError::WorkspaceDenied);
        }
        Ok(Outcome::Worktree(self.tree_snapshot(tree, root)?))
    }

    pub(super) fn import_file(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        worktree_id: &TaskId,
        path: &WorkspaceRelativePath,
    ) -> Result<Outcome, BackendStateError> {
        let tree = self.worktree(context, root, worktree_id)?;
        crate::WorkspacePathResolver::new(tree.path.clone())?.resolve_new_file(path)?;
        crate::WorkspacePathResolver::new(root.to_owned())?.resolve_new_file(path)?;
        let mut fields = serde_json::Map::new();
        fields.insert(
            "worktree".into(),
            serde_json::to_value(&tree).map_err(|_| invalid_result())?,
        );
        fields.insert("path".into(), path.as_str().into());
        let result = self.dispatch_git(context, root, OP_IMPORT_FILE, fields)?;
        let imported: client_api::git::TaskWorktree = Self::parse(result, "worktree")?;
        Ok(Outcome::Worktree(self.tree_snapshot(imported, root)?))
    }

    pub(super) fn discard_worktree(
        &self,
        context: &GitDispatchContext,
        root: &Path,
        worktree_id: &TaskId,
    ) -> Result<Outcome, BackendStateError> {
        let tree = self.worktree(context, root, worktree_id)?;
        let mut fields = serde_json::Map::new();
        fields.insert(
            "worktree".into(),
            serde_json::to_value(&tree).map_err(|_| invalid_result())?,
        );
        let result = self.dispatch_git(context, root, OP_DISCARD_WORKTREE, fields)?;
        let discarded: client_api::git::TaskWorktree = Self::parse(result, "worktree")?;
        Ok(Outcome::Worktree(self.tree_snapshot(discarded, root)?))
    }

    pub(super) fn repository_directory(
        &self,
        root: &Path,
        id: &str,
    ) -> Result<std::path::PathBuf, BackendStateError> {
        let resolver = crate::WorkspacePathResolver::new(root.to_owned())?;
        let relative = if id == "root" {
            None
        } else {
            Some(
                WorkspaceRelativePath::parse(
                    id.strip_prefix("path:")
                        .ok_or(BackendStateError::WorkspaceDenied)?,
                )
                .map_err(|_| BackendStateError::WorkspaceDenied)?,
            )
        };
        resolver
            .resolve_directory(relative.as_ref())
            .map_err(Into::into)
    }

    pub(super) fn tree_snapshot(
        &self,
        tree: client_api::git::TaskWorktree,
        root: &Path,
    ) -> Result<WorktreeSnapshot, BackendStateError> {
        if !path_matches(&tree.repository_root, root) {
            return Err(BackendStateError::WorkspaceDenied);
        }
        require_safe_id(tree.task_id.as_str())?;
        Ok(WorktreeSnapshot {
            workspace_id: self.workspace_id.clone(),
            worktree_id: tree.task_id,
            base_commit: tree.base_commit,
            state: tree.state,
            conflict: tree.conflict,
        })
    }
}
