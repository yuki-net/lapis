use crate::BackendStateError;
use client_api::git::{GitDiffSnapshot, GitSnapshot, TaskWorktree, WorktreeSnapshot};
use client_api::{
    WorkspaceOperation as Operation, WorkspaceOperationResponse as Outcome, WorkspaceRelativePath,
};
use editor_core::{TaskId, WorkspaceId};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub use git::{GitDispatchContext, GitOperationExecutor};
mod git;

pub(crate) struct WorkspaceOperations {
    /// git wire 操作を拡張ディスパッチへ橋渡しする実行器 (#446 part 2)。
    git: Option<Arc<dyn GitOperationExecutor>>,
    processes: Option<Arc<dyn process::ProcessRegistry>>,
    workspace_id: WorkspaceId,
}

static NEXT_WORKTREE_RESOURCE: AtomicU64 = AtomicU64::new(1);

impl WorkspaceOperations {
    pub fn new(
        git: Option<Arc<dyn GitOperationExecutor>>,
        processes: Option<Arc<dyn process::ProcessRegistry>>,
        workspace_id: &client_api::WorkspaceId,
    ) -> Self {
        Self {
            git,
            processes,
            workspace_id: WorkspaceId::new(workspace_id.as_str()),
        }
    }
    pub fn execute(
        &self,
        context: &GitDispatchContext,
        operation: Operation,
        root: &Path,
    ) -> Result<Outcome, BackendStateError> {
        match operation {
            Operation::GitRepositories => self.git_repositories(context, root),
            Operation::RepositoryGitStatus { repository_id } => {
                let directory = self.repository_directory(root, &repository_id)?;
                let status = self.git_status(context, root, &directory, None)?;
                Ok(Outcome::RepositoryGitStatus {
                    repository_id,
                    status,
                })
            }
            Operation::RepositoryGitAction {
                repository_id,
                request,
            } => {
                let directory = self.repository_directory(root, &repository_id)?;
                self.git_action(context, root, &directory, request)
            }
            Operation::GitAction { worktree, request } => {
                let directory = self.worktree_directory(context, root, worktree.as_ref())?;
                self.git_action(context, root, &directory, request)
            }
            Operation::GitStatus { worktree } => {
                let directory = self.worktree_directory(context, root, worktree.as_ref())?;
                Ok(Outcome::GitStatus(self.git_status(
                    context,
                    root,
                    &directory,
                    worktree.as_ref(),
                )?))
            }
            Operation::GitDiff { path, worktree } => {
                let directory = self.worktree_directory(context, root, worktree.as_ref())?;
                self.git_diff(context, root, &directory, &path)
            }
            Operation::Worktrees => self.git_worktrees(context, root),
            Operation::CreateWorktree => self.create_worktree(context, root),
            Operation::ImportFile { worktree_id, path } => {
                self.import_file(context, root, &worktree_id, &path)
            }
            Operation::DiscardWorktree { worktree_id } => {
                self.discard_worktree(context, root, &worktree_id)
            }
            Operation::Processes => {
                let processes = self
                    .processes
                    .as_ref()
                    .ok_or(BackendStateError::Unsupported)?;
                Ok(Outcome::Processes(
                    processes.snapshot(Some(&self.workspace_id)),
                ))
            }
            Operation::TerminateProcess { root_id } => {
                let processes = self
                    .processes
                    .as_ref()
                    .ok_or(BackendStateError::Unsupported)?;
                processes
                    .terminate(Some(&self.workspace_id), &root_id)
                    .map_err(process_problem)?;
                Ok(Outcome::Completed)
            }
        }
    }
}

fn process_problem(error: process::ProcessError) -> BackendStateError {
    match error.kind() {
        // 所有外・不存在を区別せず、他 Workspace の root ID を探索させない。
        process::ProcessErrorKind::NotFound | process::ProcessErrorKind::NotOwned => {
            BackendStateError::WorkspaceDenied
        }
        process::ProcessErrorKind::Io => {
            BackendStateError::Operation("process operation failed".to_owned())
        }
    }
}
pub(crate) fn require_safe_id(id: &str) -> Result<(), BackendStateError> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || value == b'-' || value == b'_')
    {
        return Err(BackendStateError::WorkspaceDenied);
    }
    Ok(())
}

/// Worktree に割り当てる ID。既存 worktree と衝突しない `task-...` を返す。
fn allocate_worktree_id(trees: &[TaskWorktree]) -> Result<TaskId, BackendStateError> {
    loop {
        let sequence = NEXT_WORKTREE_RESOURCE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .map_err(|_| BackendStateError::CounterOverflow)?;
        let id = TaskId::new(format!(
            "task-{}-{}-{sequence}",
            unix_time_ms(),
            std::process::id()
        ));
        if !trees.iter().any(|tree| tree.task_id == id) {
            return Ok(id);
        }
    }
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
fn path_matches(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .is_ok_and(|left| right.canonicalize().is_ok_and(|right| left == right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_ids_stay_within_the_safe_character_set() {
        let trees = Vec::new();
        let id = allocate_worktree_id(&trees).unwrap();
        require_safe_id(id.as_str()).unwrap();
        for invalid in ["", "..", "../escape", "/absolute", "nested/task"] {
            assert!(require_safe_id(invalid).is_err());
        }
    }
}
