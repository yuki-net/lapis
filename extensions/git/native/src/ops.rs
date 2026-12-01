//! `git.v1.*` dispatch 操作と Host 専用通知の実装。
//!
//! payload の `root` と `workspace_id` は Host が dispatch 時に付与する。Client は
//! 相対 path と worktree ID だけを送り、絶対 path は拡張の中だけで扱う。

use std::{
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use git::{GitActionRequest, GitBackend, TaskWorktree, WorktreeSnapshot};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{
    ExtensionState, error_json, git_error, project_status, relative_path, repository_snapshot,
};

/// dispatch の操作名。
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

static NEXT_WORKTREE: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize)]
struct Common {
    workspace_id: String,
    root: String,
}

#[derive(Deserialize)]
struct StatusRequest {
    #[serde(flatten)]
    common: Common,
    repository_id: Option<String>,
    worktree_id: Option<String>,
}

#[derive(Deserialize)]
struct DiffRequest {
    #[serde(flatten)]
    common: Common,
    repository_id: Option<String>,
    worktree_id: Option<String>,
    path: String,
}

#[derive(Deserialize)]
struct ActionRequest {
    #[serde(flatten)]
    common: Common,
    repository_id: Option<String>,
    worktree_id: Option<String>,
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
    worktree_id: String,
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

/// Client から届く相対 path を検証する。絶対 path・drive prefix・`..`・`\` 区切りを拒否する。
fn relative(text: &str) -> Result<PathBuf, String> {
    if text.is_empty() || text.contains('\\') || has_drive_prefix(text) {
        return Err("path must be relative".to_owned());
    }
    let path = Path::new(text);
    if path.is_absolute() {
        return Err("path must be relative".to_owned());
    }
    for component in path.components() {
        if !matches!(component, Component::Normal(_)) {
            return Err("path is outside the workspace".to_owned());
        }
    }
    Ok(path.to_owned())
}

/// Windows の drive prefix（`C:`）だけを拒否する。POSIX の `:` 入りファイル名は許可する。
fn has_drive_prefix(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// action の対象 path を相対形式で検証し、解決後の親が作業ディレクトリ内にあることを
/// 確認する。削除済みファイルも対象にできるよう、ファイル自身ではなく親を解決する。
fn require_action_path(directory: &Path, text: &str) -> Result<(), String> {
    let relative = relative(text)?;
    let candidate = directory.join(relative);
    let parent = candidate.parent().unwrap_or(directory);
    let root = directory
        .canonicalize()
        .map_err(|_| "directory is outside the workspace".to_owned())?;
    let parent = parent
        .canonicalize()
        .map_err(|_| "path is outside the workspace".to_owned())?;
    if !parent.starts_with(&root) {
        return Err("path is outside the workspace".to_owned());
    }
    Ok(())
}

/// directory が Workspace root の中にあることを解決後に確認する。
fn require_within(root: &Path, directory: &Path) -> Result<(), String> {
    let root = root
        .canonicalize()
        .map_err(|_| "directory is outside the workspace".to_owned())?;
    let directory = directory
        .canonicalize()
        .map_err(|_| "directory is outside the workspace".to_owned())?;
    if !directory.starts_with(&root) {
        return Err("directory is outside the workspace".to_owned());
    }
    Ok(())
}

fn require_safe_id(text: &str) -> Result<(), String> {
    if text.is_empty()
        || text.len() > 128
        || !text
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || value == b'-' || value == b'_')
    {
        return Err("invalid worktree id".to_owned());
    }
    Ok(())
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

fn worktree(
    state: &ExtensionState,
    root: &Path,
    worktree_id: &str,
) -> Result<TaskWorktree, String> {
    require_safe_id(worktree_id)?;
    let task = editor_core::TaskId::new(worktree_id);
    state
        .backend()
        .worktrees(root)
        .map_err(git_error)?
        .into_iter()
        .find(|tree| tree.task_id == task && same_root(&tree.repository_root, root))
        .ok_or_else(|| error_json("invalid_output", "worktree not found"))
}

fn directory(
    state: &ExtensionState,
    root: &Path,
    repository_id: Option<&str>,
    worktree_id: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(worktree_id) = worktree_id {
        return Ok(worktree(state, root, worktree_id)?.path);
    }
    match repository_id {
        None | Some("root") => Ok(root.to_owned()),
        Some(id) => {
            let relative = relative(
                id.strip_prefix("path:")
                    .ok_or_else(|| "invalid repository id".to_owned())?,
            )?;
            let directory = root.join(relative);
            require_within(root, &directory)?;
            Ok(directory)
        }
    }
}

fn allocate_worktree_id(trees: &[TaskWorktree]) -> editor_core::TaskId {
    loop {
        let sequence = NEXT_WORKTREE.fetch_add(1, Ordering::Relaxed);
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let id =
            editor_core::TaskId::new(format!("task-{millis}-{}-{sequence}", std::process::id()));
        if !trees.iter().any(|tree| tree.task_id == id) {
            return id;
        }
    }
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
            state.watch_workspace(&request.common.workspace_id, &root);
            let directory = directory(
                state,
                &root,
                request.repository_id.as_deref(),
                request.worktree_id.as_deref(),
            )?;
            let status = state.backend().status(&directory).map_err(git_error)?;
            let worktree = request.worktree_id.as_deref().map(editor_core::TaskId::new);
            let mut snapshot =
                project_status(&status, &request.common.workspace_id, worktree.clone())?;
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
            state.watch_workspace(&request.common.workspace_id, &root);
            let directory = directory(
                state,
                &root,
                request.repository_id.as_deref(),
                request.worktree_id.as_deref(),
            )?;
            let diff = state
                .backend()
                .diff(&directory, &relative(&request.path)?)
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
            state.watch_workspace(&request.common.workspace_id, &root);
            let directory = directory(
                state,
                &root,
                request.repository_id.as_deref(),
                request.worktree_id.as_deref(),
            )?;
            let mutation = request.request.action.is_mutation();
            if let Some(path) = request.request.action.path() {
                require_action_path(&directory, path)?;
            }
            let result = state
                .backend()
                .execute(&directory, request.request)
                .map_err(git_error)?;
            if mutation
                && let Ok(status) = state.backend().status(&directory)
                && let Ok(id) = ExtensionState::repository_id(&root, &directory)
            {
                let snapshot = project_status(&status, &request.common.workspace_id, None)?;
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
                .map(|tree| worktree_snapshot(&tree, &request.workspace_id))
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
            let tree = worktree(state, &root, &request.worktree_id)?;
            Ok(json!({
                "worktree": tree,
                "repository_root": request.common.root,
            }))
        }
        OP_CREATE_WORKTREE => {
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
            let task = allocate_worktree_id(&trees);
            let tree = state
                .backend()
                .create_worktree(&root, &task)
                .map_err(git_error)?;
            let snapshot = worktree_snapshot(&tree, &request.workspace_id);
            state.publish_worktree(&request.workspace_id, snapshot.clone());
            Ok(json!({
                "worktree": snapshot,
                "repository_root": request.root,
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
            let path = relative(path)?;
            let tree = worktree(state, &root, &request.worktree_id)?;
            let tree = state
                .backend()
                .import_file(&tree, &path)
                .map_err(git_error)?;
            let snapshot = worktree_snapshot(&tree, &request.common.workspace_id);
            state.publish_worktree(&request.common.workspace_id, snapshot.clone());
            Ok(json!({
                "worktree": snapshot,
                "repository_root": request.common.root,
            }))
        }
        OP_DISCARD_WORKTREE => {
            let request: WorktreeMutationRequest =
                serde_json::from_value(payload.clone()).map_err(|_| "invalid payload")?;
            let root = root_of(&request.common)?;
            state.watch_workspace(&request.common.workspace_id, &root);
            let tree = worktree(state, &root, &request.worktree_id)?;
            let tree = state.backend().discard_worktree(&tree).map_err(git_error)?;
            let snapshot = worktree_snapshot(&tree, &request.common.workspace_id);
            state.publish_worktree(&request.common.workspace_id, snapshot.clone());
            Ok(json!({
                "worktree": snapshot,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_only_reject_escaping_forms() {
        // POSIX の正当なファイル名（`:` を含む）は許可する。
        assert!(relative("notes:draft.txt").is_ok());
        assert!(relative("sub/notes:draft.txt").is_ok());
        // drive prefix と `..` は拒否する。
        assert!(relative("C:/outside").is_err());
        assert!(relative("../outside").is_err());
        assert!(relative("sub/../outside").is_err());
        assert!(relative("sub\\child").is_err());
    }

    #[test]
    fn action_paths_stay_inside_the_working_directory() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("note.txt"), "base").unwrap();
        std::fs::write(root.join("sub/child.txt"), "base").unwrap();

        assert!(require_action_path(&root, "note.txt").is_ok());
        assert!(require_action_path(&root, "sub/child.txt").is_ok());
        // 削除済みファイルも、親が Workspace 内なら stage / unstage できる。
        assert!(require_action_path(&root, "deleted.txt").is_ok());
        for path in [
            "../outside.txt",
            "/absolute.txt",
            "C:/outside.txt",
            "sub/../../x",
        ] {
            assert!(
                require_action_path(&root, path).is_err(),
                "{path} must be rejected"
            );
        }
    }
}
