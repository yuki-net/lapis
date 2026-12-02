use std::sync::Arc;

use types::editor_core::WorkspaceId;
use types::workbench::{
    ConversationViewState, SharedWorkspaceView, VersionedViewState, WorkbenchConnection,
    WorkbenchReplica, WorkbenchUpdate, WorkbenchWritePlan,
};

#[cfg(test)]
mod tests;
mod watch;

pub use watch::WorkbenchWatch;

/// Client??????????????Host??????????
pub struct WorkbenchSync {
    connection: Arc<dyn WorkbenchConnection>,
    workspace: Option<WorkspaceId>,
    replica: WorkbenchReplica,
}

/// Host から取得した snapshot を複製へ取り込み、適用が確定した値だけを watch へ公開する。
///
/// 競合や同一 revision で適用できなかった場合は公開しない。Web の event pump は
/// `workbench.changed` のたびにこれを呼び、確定値だけを UI へ渡す。
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
pub(crate) fn apply_remote_snapshot(
    replica: &mut WorkbenchReplica,
    watch: &WorkbenchWatch,
    snapshot: VersionedViewState,
) -> Result<Option<VersionedViewState>, String> {
    let applied = replica.refresh(snapshot)?;
    if let Some(state) = &applied
        && let Some(view) = state.view.clone()
    {
        watch.publish(state.revision, view);
    }
    Ok(applied)
}

/// 文書保存で送る view を組む（#418 の巻き戻し防止）。
///
/// 構造（layout / パネル表示 / workbench）は Host で確定済みの値だけを正本とし、
/// 共有文書状態は呼び出し元の現在値にする。確定値が無い場合は `None`。
/// 確定値が無い文書保存から Workbench を新規作成しない。
pub(crate) fn document_save_view(
    confirmed: Option<&VersionedViewState>,
    workspace: SharedWorkspaceView,
) -> Option<ConversationViewState> {
    let view = confirmed?.view.as_ref()?;
    Some(ConversationViewState {
        layout: view.layout.clone(),
        show_panel_controls: view.show_panel_controls,
        workbench: view.workbench.clone(),
        workspace: Some(workspace),
        chrome: None,
    })
}

/// 明示的な表示変更で送る view。渡された構造を `for_shared_workbench` で整え、
/// 共有先へアクティブタブを漏らさないようにしてから現在の共有文書状態を合成する。
pub(crate) fn explicit_view(
    view: &ConversationViewState,
    workspace: SharedWorkspaceView,
) -> ConversationViewState {
    let mut shared = view.clone().for_shared_workbench();
    shared.workspace = Some(workspace);
    shared
}

/// 送る値が Host の確定値と同一か。同一なら送信して revision を進めない。
pub(crate) fn is_confirmed(
    confirmed: Option<&VersionedViewState>,
    view: &ConversationViewState,
) -> bool {
    confirmed.and_then(|state| state.view.as_ref()) == Some(view)
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkbenchSyncResult {
    Updated(VersionedViewState),
    Conflict(VersionedViewState),
}

impl WorkbenchSync {
    pub fn new(connection: Arc<dyn WorkbenchConnection>) -> Self {
        Self {
            connection,
            workspace: None,
            replica: WorkbenchReplica::default(),
        }
    }

    pub fn open(&mut self, workspace: WorkspaceId) -> Result<VersionedViewState, String> {
        self.replica.ensure_can_open()?;
        let snapshot = self.connection.get(&workspace)?;
        self.replica.open(snapshot.clone())?;
        self.workspace = Some(workspace);
        Ok(snapshot)
    }

    pub fn pending(&self) -> Option<&ConversationViewState> {
        self.replica.pending()
    }
    pub fn confirmed(&self) -> Option<&VersionedViewState> {
        self.replica.confirmed()
    }
    pub fn conflict(&self) -> Option<&VersionedViewState> {
        self.replica.conflict()
    }

    pub fn refresh(&mut self) -> Result<Option<VersionedViewState>, String> {
        let workspace = self.workspace.as_ref().ok_or("Workspace??????????")?;
        let snapshot = self.connection.get(workspace)?;
        self.replica.refresh(snapshot)
    }

    /// 文書保存で送る view。構造の正本はこの同期状態が持つ確定値（#418）。
    pub fn document_save_view(
        &self,
        workspace: SharedWorkspaceView,
    ) -> Option<ConversationViewState> {
        document_save_view(self.confirmed(), workspace)
    }

    /// 明示的な表示変更で送る view。
    pub fn explicit_view(
        view: &ConversationViewState,
        workspace: SharedWorkspaceView,
    ) -> ConversationViewState {
        explicit_view(view, workspace)
    }

    /// 送る値が確定値と同一か。同一なら revision を進めない。
    pub fn is_confirmed(&self, view: &ConversationViewState) -> bool {
        is_confirmed(self.confirmed(), view)
    }

    /// 新しい接続で正本を確認し、未確定値を保持してから接続を交換する。
    pub fn reconnect(
        &mut self,
        connection: Arc<dyn WorkbenchConnection>,
    ) -> Result<Option<VersionedViewState>, String> {
        let workspace = self
            .workspace
            .as_ref()
            .ok_or("Workspaceが接続されていません")?;
        let snapshot = connection.get(workspace)?;
        let refreshed = self.replica.refresh(snapshot)?;
        self.connection = connection;
        Ok(refreshed)
    }

    pub fn save(&mut self, view: ConversationViewState) -> Result<WorkbenchSyncResult, String> {
        let plan = self.replica.stage(view)?;
        let workspace = self.workspace.as_ref().ok_or("Workspace??????????")?;
        let result = match plan {
            WorkbenchWritePlan::Conflict(snapshot) => {
                return Ok(WorkbenchSyncResult::Conflict(snapshot));
            }
            WorkbenchWritePlan::Update { revision, view } => {
                self.connection.update(workspace, revision, view)?
            }
        };
        Ok(match self.replica.finish(result)? {
            WorkbenchUpdate::Updated(snapshot) => WorkbenchSyncResult::Updated(snapshot),
            WorkbenchUpdate::Conflict(snapshot) => WorkbenchSyncResult::Conflict(snapshot),
        })
    }

    /// ????Host??????????????????????
    pub fn accept_remote(&mut self) -> Result<VersionedViewState, String> {
        self.replica.accept_remote()
    }

    /// 送信が中断された値を再送する。競合している場合は上書きしない。
    pub fn retry_pending(&mut self) -> Result<WorkbenchSyncResult, String> {
        let pending = self
            .replica
            .pending()
            .cloned()
            .ok_or("未確定のWorkbench変更がありません")?;
        self.save(pending)
    }

    /// ??????????????????????revision?????????
    pub fn retry_local(&mut self) -> Result<WorkbenchSyncResult, String> {
        let pending = self.replica.prepare_retry()?;
        self.save(pending)
    }
}
