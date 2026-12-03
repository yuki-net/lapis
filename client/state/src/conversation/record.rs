use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use client_terminal_state::RestoredTerminal;
use protocol_types::editor_core::{ConversationId, TaskId, WorkspaceId};
use protocol_types::workspace::WorkspaceError;

use crate::{ConversationViewState, Project, SourceRole, WorkspaceViewState};

pub(super) fn new_conversation_id() -> Result<ConversationId, WorkspaceError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| WorkspaceError::new("Conversation IDを生成できません"))?;
    let mut value = String::with_capacity(45);
    value.push_str("conversation-");
    for byte in bytes {
        use std::fmt::Write;
        write!(&mut value, "{byte:02x}").expect("Stringへの書き込み");
    }
    Ok(ConversationId::new(value))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConversationRecord {
    pub id: ConversationId,
    pub title: String,
    pub workspace: WorkspaceViewState,
    pub view: ConversationViewState,
    pub terminals: Vec<RestoredTerminal>,
    /// Subとして選んだ別ソースのroot。Primaryは`workspace.root`が現在の作業環境を表す。
    #[serde(default)]
    pub sub_root: Option<PathBuf>,
    /// 現在開いているGit Worktree。未設定ならソースrootで作業中。
    #[serde(default)]
    pub active_worktree: Option<WorktreeSelection>,
    #[serde(default)]
    pub source_role: SourceRole,
    #[serde(default)]
    pub other_workspace: Option<WorkspaceViewState>,
    #[serde(default)]
    pub other_terminals: Vec<RestoredTerminal>,
    #[serde(default)]
    pub parked_sources: Vec<ParkedSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParkedSource {
    pub workspace: WorkspaceViewState,
    pub terminals: Vec<RestoredTerminal>,
}

/// 現在の作業環境が指すGit Worktreeと、それを選んだソースのrole。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeSelection {
    pub role: SourceRole,
    pub id: TaskId,
}

impl ConversationRecord {
    /// 現在の作業環境のroot。Worktreeへ切り替え中ならそのrootを返す。
    pub(super) fn active_root(&self) -> Option<&Path> {
        self.workspace.root.as_deref()
    }

    /// 指定したroleのソースroot。未切替ならsub_root、切替済みなら退避中のother_workspaceを使う。
    pub(super) fn role_root(&self, role: SourceRole) -> Option<&Path> {
        if self.source_role == role {
            self.active_root()
        } else {
            self.other_workspace
                .as_ref()
                .and_then(|workspace| workspace.root.as_deref())
                .or(self.sub_root.as_deref())
        }
    }

    /// この記録が所属するProject。現在のrootまたは退避中のrootがProjectのソースに含まれる。
    pub(super) fn project<'a>(&self, projects: &'a [Project]) -> Option<&'a Project> {
        projects.iter().find(|project| {
            let current = self.active_root();
            let parked = self
                .other_workspace
                .as_ref()
                .and_then(|workspace| workspace.root.as_deref());
            project
                .sources()
                .any(|source| Some(source.as_path()) == current || Some(source.as_path()) == parked)
        })
    }
}

pub type ConversationState = (
    Vec<Project>,
    Vec<ConversationRecord>,
    Option<ConversationId>,
);

pub trait ConversationRepository: Send + Sync {
    fn load(&self) -> Result<ConversationState, WorkspaceError>;
    fn save(
        &self,
        expected: &ConversationState,
        projects: &[Project],
        records: &[ConversationRecord],
        active: &ConversationId,
    ) -> Result<(), WorkspaceError>;

    /// Workbenchの表示変更を、ローカル保存を待たずに共有先へ通知する。
    /// 共有先を持たないRepositoryは何もしない。
    fn publish_workbench(
        &self,
        _view: &ConversationViewState,
        _workspace: &WorkspaceViewState,
    ) -> Result<(), WorkspaceError> {
        Ok(())
    }

    /// 競合中のWorkbenchをHostの状態で置き換え、UIへ適用するレイアウトを返す。
    /// 競合を扱わないRepositoryはNoneを返す。
    fn accept_workbench_remote(&self) -> Result<Option<ConversationViewState>, WorkspaceError> {
        Ok(None)
    }

    /// 競合中のローカル変更を最新のHost revisionで再送する。
    /// 競合を扱わないRepositoryは何もしない。
    fn retry_workbench_local(&self) -> Result<(), WorkspaceError> {
        Ok(())
    }

    /// 現在の Workspace を切り替える。共有を持たない実装は no-op。 */
    fn set_workspace(&self, _workspace: Option<&WorkspaceId>) {}
}
