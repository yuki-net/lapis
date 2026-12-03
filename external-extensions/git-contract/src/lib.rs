//! Git 拡張の契約。Git の型・操作・状態はこの crate だけが正本を持つ。

use std::{fmt, path::PathBuf};

use protocol_types::editor_core::TaskId;
use serde::{Deserialize, Serialize};

mod action;
mod connection;
pub use action::{ConflictSide, GitAction, GitActionRequest, GitActionResult, GitStash};
pub use connection::{
    GitConnection, GitDiffSnapshot, GitFileSnapshot, GitRepositorySnapshot, GitRepositoryStatus,
    GitSnapshot, GitSubscription, GitUpdate, WorktreeSnapshot,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub kind: ChangeKind,
    pub staged: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryStatus {
    pub root: PathBuf,
    pub branch: String,
    pub head: String,
    pub files: Vec<ChangedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: PathBuf,
    pub additions: usize,
    pub deletions: usize,
    pub patch: String,
    pub binary: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeState {
    Active,
    Conflict,
    Integrated,
    Discarded,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskWorktree {
    pub task_id: TaskId,
    pub repository_root: PathBuf,
    pub path: PathBuf,
    pub base_commit: String,
    pub state: WorktreeState,
    pub conflict: Option<String>,
}

pub trait GitWatch: Send {
    fn take_changed(&self) -> bool;
    fn is_healthy(&self) -> bool {
        true
    }
}

pub trait GitBackend: Send + Sync {
    fn watch_repository(
        &self,
        _repository: &std::path::Path,
        _notify: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn GitWatch>, GitError> {
        Err(GitError::new(
            GitErrorKind::Io,
            "repository watch is unsupported",
        ))
    }

    fn discover_repositories(
        &self,
        _workspace: &std::path::Path,
    ) -> Result<Vec<PathBuf>, GitError> {
        Err(GitError::new(
            GitErrorKind::Io,
            "repository discovery is unsupported",
        ))
    }

    fn execute(
        &self,
        _repository: &std::path::Path,
        _request: GitActionRequest,
    ) -> Result<GitActionResult, GitError> {
        Err(GitError::new(GitErrorKind::Io, "Git操作に対応していません"))
    }
    fn status(&self, repository: &std::path::Path) -> Result<RepositoryStatus, GitError>;
    fn diff(
        &self,
        repository: &std::path::Path,
        path: &std::path::Path,
    ) -> Result<FileDiff, GitError>;
    fn create_worktree(
        &self,
        repository: &std::path::Path,
        task_id: &TaskId,
    ) -> Result<TaskWorktree, GitError>;
    fn worktrees(&self, repository: &std::path::Path) -> Result<Vec<TaskWorktree>, GitError>;
    fn import_file(
        &self,
        worktree: &TaskWorktree,
        path: &std::path::Path,
    ) -> Result<TaskWorktree, GitError>;
    fn discard_worktree(&self, worktree: &TaskWorktree) -> Result<TaskWorktree, GitError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitErrorKind {
    Io,
    NotRepository,
    Conflict,
    InvalidOutput,
    /// Client の接続方式では同期 port に載せられない操作。表示は message を使う。
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitError {
    kind: GitErrorKind,
    message: String,
}

impl GitError {
    pub fn new(kind: GitErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> GitErrorKind {
        self.kind
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for GitError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_and_repository_are_separate_models() {
        let worktree = TaskWorktree {
            task_id: TaskId::new("task-1"),
            repository_root: PathBuf::from("repo"),
            path: PathBuf::from("worktree"),
            base_commit: "abc".to_owned(),
            state: WorktreeState::Active,
            conflict: None,
        };
        assert_ne!(worktree.repository_root, worktree.path);
    }
}
