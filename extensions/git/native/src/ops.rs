//! `git.v1.*` dispatch 操作と Host 専用通知の実装。
//!
//! payload / result は Host の橋渡し層（host/runtime/src/operations/git.rs）が定める JSON。
//! 絶対 path は Host と拡張の間だけでやり取りし、wire の結果へは相対 path しか出さない。

use std::path::{Path, PathBuf};

use git::{GitActionRequest, GitBackend, TaskWorktree, WorktreeSnapshot};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{
    ExtensionState, error_json, git_error, project_status, relative_path, repository_snapshot,
};

/// dispatch の操作名。host/runtime/src/operations/git.rs の OP_* と同じ。
pub(crate) const OP_REPOSITORIES: &str = "git.v1.repositories";
pub(crate) const OP_STATUS: &str = "git.v1.status";
pub(crate) const OP_DIFF: &str = "git.v1.diff";
pub(crate) const OP_ACTION: &str = "git.v1.action";
pub(crate) const OP_WORKTREES: &str = "git.v1.worktrees";
pub(crate) const OP_WORKTREE: &str = "git.v1.worktree";
pub(crate) const OP_CREATE_WORKTREE: &str = "git.v1.create_worktree";
pub(crate) const OP_IMPORT_FILE: &str = "git.v1.import_file";
pub(crate) const OP_DISCARD_WORKTREE: &str = "git.v1.discard_worktree";

/// Host 専用の監視通知（extension-runtime の WORKSPACE_EVENT_OPERATION）。
pub(crate) const WORKSPACE_EVENT_OPERATION: &str = "lapis.system.workspace_event";
/// Host 専用のライフサイクル通知。現状は受け取るだけで何もしない。
pub(crate) const SESSION_DETACHED_OPERATION: &str = "lapis.system.session-detached";
pub(crate) const RELEASE_CLAIMS_OPERATION: &str = "lapis.system.release-claims";

#[derive(Deserialize)]
struct Common {
    workspace_id: String,
    root: String,
}

#[derive(Deserialize)]
struct StatusRequest {
    #[serde(flatten)]
    common: Common,
    directory: String,
    worktree_id: Option<String>,
}

#[derive(Deserialize)]
struct DiffRequest {
    #[serde(flatten)]
    common: Common,
    directory: String,
    path: String,
}

#[derive(Deserialize)]
struct ActionRequest {
    #[serde(flatten)]
    common: Common,
    directory: String,
    request: GitActionRequest,
}

#[derive(Deserialize)]
struct WorktreeRequest {
    #[serde(flatten)]
    common: Common,
    worktree_id: String,
}

#[derive(Deserialize)]
struct WorktreeMutationRequest {
    #[serde(flatten)]
    common: Common,
    worktree: TaskWorktree,
    path: Option<String>,
}

fn common(payload: &Value) -> Result<Common, String> {
    serde_json::from_value(payload.clone()).map_err(|_| "invalid payload".to_owned())
}

fn root_of(common: &Common) -> Result<PathBuf, String> {
    let path = PathBuf::from(&common.root);
    if !path.is_absolute() {
        return Err("root must be absolute".to_owned());
    }
    Ok(path)
}

fn directory_of(text: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err("directory must be absolute".to_owned());
    }
    Ok(path)
}

fn worktree_snapshot(tree: &TaskWorktree, workspace_id: &str) -> WorktreeSnapshot {
    WorktreeSnapshot {
        workspace_id: editor_core::WorkspaceId::new(workspace_id),
        worktree_id: tree.task_id.clone(),
        base_commit: tree.base_commit.clone(),
        state: tree.state,
        conflict: tree.conflict.clone(),
    }
}

fn repository_root(directory: &Path) -> Value {
    directory
        .canonicalize()
        .unwrap_or_else(|_| directory.to_owned())
        .to_string_lossy()
        .into_owned()
        .into()
}

/// git.v1.* と Host 専用通知を処理する。
pub(crate) fn handle(
    state: &mut ExtensionState,
    operation: &str,
    payload: &Value,
) -> Result<Value, String> {
    match operation {
        OP_REPOSITORIES => {
            let request = common(payload)?;
            let root = root_of(&request)?;
            state.watch_workspace(&request.workspace_id, &root);
            let backend = state.backend();
            let found = backend.discover_repositories(&root).map_err(git_error)?;
            let repositories = found
                .iter()
                .map(|path| repository_snapshot(&root, path))
                .collect::<Result<Vec<_>, _>>()?;
            state.publish_repositories(&request.workspace_id, repositories.clone());
            Ok(json!({
                "repositories": repositories,
                "repository_root": request.root,
            }))
        }
        OP_STATUS => {
            let request: StatusRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            let directory = directory_of(&request.directory)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let status = state.backend().status(&directory).map_err(git_error)?;
            let worktree = request.worktree_id.as_deref().map(editor_core::TaskId::new);
            let mut snapshot =
                project_status(&status, &request.common.workspace_id, worktree.clone());
            // worktree の status は repository 一覧の id にはならないため event としては出さず、
            // 応答だけに載せる（worktree の変化は worktrees_changed で届く）。
            if worktree.is_none()
                && let Ok(id) = ExtensionState::repository_id(&root, &directory)
            {
                snapshot.revision =
                    state.publish_status(&request.common.workspace_id, id, snapshot.clone());
            }
            Ok(json!({
                "snapshot": snapshot,
                "repository_root": repository_root(&directory),
            }))
        }
        OP_DIFF => {
            let request: DiffRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            let directory = directory_of(&request.directory)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let diff = state
                .backend()
                .diff(&directory, Path::new(&request.path))
                .map_err(git_error)?;
            Ok(json!({
                "diff": {
                    "path": relative_path(&diff.path),
                    "additions": diff.additions,
                    "deletions": diff.deletions,
                    "patch": diff.patch,
                    "binary": diff.binary,
                },
                "repository_root": repository_root(&directory),
            }))
        }
        OP_ACTION => {
            let request: ActionRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            let directory = directory_of(&request.directory)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let mutation = request.request.action.is_mutation();
            let result = state
                .backend()
                .execute(&directory, request.request)
                .map_err(git_error)?;
            if mutation
                && let Ok(status) = state.backend().status(&directory)
                && let Ok(id) = ExtensionState::repository_id(&root, &directory)
            {
                let snapshot = project_status(&status, &request.common.workspace_id, None);
                state.publish_status(&request.common.workspace_id, id, snapshot);
            }
            Ok(json!({
                "result": result,
                "repository_root": repository_root(&directory),
            }))
        }
        OP_WORKTREES => {
            let request = common(payload)?;
            let root = root_of(&request)?;
            state.watch_workspace(&request.workspace_id, &root);
            let trees = state
                .backend()
                .worktrees(&root)
                .map_err(git_error)?
                .into_iter()
                .filter(|tree| same_root(&tree.repository_root, &root))
                .collect::<Vec<_>>();
            Ok(json!({
                "worktrees": trees,
                "repository_root": request.root,
            }))
        }
        OP_WORKTREE => {
            let request: WorktreeRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            let task = editor_core::TaskId::new(&request.worktree_id);
            let tree = state
                .backend()
                .worktrees(&root)
                .map_err(git_error)?
                .into_iter()
                .find(|tree| tree.task_id == task && same_root(&tree.repository_root, &root))
                .ok_or_else(|| error_json("invalid_output", "worktree not found"))?;
            Ok(json!({
                "worktree": tree,
                "repository_root": request.common.root,
            }))
        }
        OP_CREATE_WORKTREE => {
            let request: WorktreeRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let task = editor_core::TaskId::new(&request.worktree_id);
            let tree = state
                .backend()
                .create_worktree(&root, &task)
                .map_err(git_error)?;
            let snapshot = worktree_snapshot(&tree, &request.common.workspace_id);
            state.publish_worktree(&request.common.workspace_id, snapshot);
            Ok(json!({
                "worktree": tree,
                "repository_root": request.common.root,
            }))
        }
        OP_IMPORT_FILE => {
            let request: WorktreeMutationRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let path = request
                .path
                .as_deref()
                .ok_or_else(|| "invalid payload".to_owned())?;
            let tree = state
                .backend()
                .import_file(&request.worktree, Path::new(path))
                .map_err(git_error)?;
            let snapshot = worktree_snapshot(&tree, &request.common.workspace_id);
            state.publish_worktree(&request.common.workspace_id, snapshot);
            Ok(json!({
                "worktree": tree,
                "repository_root": request.common.root,
            }))
        }
        OP_DISCARD_WORKTREE => {
            let request: WorktreeMutationRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let tree = state
                .backend()
                .discard_worktree(&request.worktree)
                .map_err(git_error)?;
            let snapshot = worktree_snapshot(&tree, &request.common.workspace_id);
            state.publish_worktree(&request.common.workspace_id, snapshot);
            Ok(json!({
                "worktree": tree,
                "repository_root": request.common.root,
            }))
        }
        WORKSPACE_EVENT_OPERATION => {
            let workspace_id = payload
                .get("workspace_id")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalid payload".to_owned())?;
            state.refresh_workspace(workspace_id)
        }
        SESSION_DETACHED_OPERATION | RELEASE_CLAIMS_OPERATION => Ok(json!({})),
        _ => Err(format!("unknown operation: {operation}")),
    }
}

fn same_root(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .is_ok_and(|left| right.canonicalize().is_ok_and(|right| left == right))
}
