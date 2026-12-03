use client_runtime::client_adapter::{ClientWorker, ResponseGate};
use ext_git_contract::{GitActionRequest, GitDiffSnapshot, GitSnapshot};
use ext_git_state::GitSession;
use gpui::Context;
use protocol_types::editor_core::{TaskId, WorkspaceId};

fn merge_repository_statuses(
    mut base: Vec<(ext_git_contract::GitRepositorySnapshot, GitSnapshot)>,
    updates: impl IntoIterator<Item = (ext_git_contract::GitRepositorySnapshot, GitSnapshot)>,
) -> Vec<(ext_git_contract::GitRepositorySnapshot, GitSnapshot)> {
    for (repository, incoming) in updates {
        if let Some((_, current)) = base
            .iter_mut()
            .find(|(existing, _)| existing.id == repository.id)
            && incoming.revision > current.revision
        {
            *current = incoming;
        }
    }
    base
}

mod actions;
#[cfg(test)]
mod event_order_tests;
mod header;
mod selection;
mod update;

#[derive(Default)]
pub(super) struct Snapshot {
    pub status: Option<GitSnapshot>,
    pub repositories: Vec<(ext_git_contract::GitRepositorySnapshot, GitSnapshot)>,
    pub repository_errors: Vec<(ext_git_contract::GitRepositorySnapshot, String)>,
    pub last_refresh_error: Option<String>,
    pub worktree_statuses: Vec<(TaskId, GitSnapshot)>,
    pub selected_diff: Option<GitDiffSnapshot>,
    pub inspection: Option<ext_git_state::GitDiffSelection>,
    pub output: String,
    pub stash_refs: Vec<(u32, String)>,
}
pub(super) enum GitOperation {
    Refresh,
    Import(TaskId, String),
    Discard(TaskId),
    Action(Option<TaskId>, GitActionRequest),
    RepositoryAction(String, GitActionRequest),
    RescanRepositories,
    Clear,
    CreateWorktree,
    ApplyUpdate(ext_git_contract::GitUpdate),
    RefreshWorktrees,
    RefreshRepositories,
}
#[derive(Clone, Copy)]
pub(crate) enum GitInputKind {
    Commit,
    Amend,
    CreateBranch,
    SwitchBranch,
    DeleteBranch,
    Merge,
    StashPush,
    StashApply,
    StashPop,
    StashDrop,
}
impl GitInputKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Commit => "Commit message",
            Self::Amend => "Amend message",
            Self::CreateBranch => "作成するBranch名",
            Self::SwitchBranch => "切り替えるBranch名",
            Self::DeleteBranch => "削除するBranch名",
            Self::Merge => "MergeするBranch名",
            Self::StashPush => "Stash message",
            Self::StashApply => "適用するStash番号（0から）",
            Self::StashPop => "PopするStash番号（0から）",
            Self::StashDrop => "削除するStash番号（0から）",
        }
    }
}
#[derive(Clone)]
pub struct GitInputRequest {
    kind: GitInputKind,
    workspace: WorkspaceId,
    worktree: Option<TaskId>,
    repository_id: Option<String>,
    head: String,
    stash_refs: Vec<(u32, String)>,
}
impl GitInputRequest {
    pub fn title(&self) -> &'static str {
        self.kind.title()
    }
}
#[derive(Clone)]
pub enum GitEvent {
    Input(GitInputRequest),
    DiscardWorktree {
        workspace: WorkspaceId,
        worktree: TaskId,
    },
    OpenWorktree {
        workspace: WorkspaceId,
        worktree: Option<TaskId>,
    },
}
pub struct GitFeature {
    worker: ClientWorker<GitSession>,
    backend: std::sync::Arc<dyn ext_git_contract::GitConnection>,
    subscription_generation: u64,
    worktree_refresh_generation: u64,
    repository_refresh_generation: u64,
    workspace: Option<WorkspaceId>,
    gate: ResponseGate,
    pending: usize,
    pub(super) snapshot: Snapshot,
    pub(super) message: String,
    message_from_refresh: bool,
    pub(super) target: Option<TaskId>,
    pub(super) context_label: String,
}
impl gpui::EventEmitter<GitEvent> for GitFeature {}

impl GitFeature {
    pub fn new(session: GitSession, _cx: &mut Context<Self>) -> Self {
        let backend = session.backend();
        Self {
            worker: ClientWorker::new(session),
            backend,
            subscription_generation: 0,
            worktree_refresh_generation: 0,
            repository_refresh_generation: 0,
            workspace: None,
            gate: ResponseGate::default(),
            pending: 0,
            snapshot: Snapshot::default(),
            message: String::new(),
            message_from_refresh: false,
            target: None,
            context_label: String::new(),
        }
    }
}
