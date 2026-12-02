//! ClientとHostが共有する作業画面の配置値。

mod layout;
mod replica;
mod session;
mod tab;
#[cfg(test)]
mod tests;
mod version;
mod workspace_view;

pub use layout::{
    PanelLayoutViewState, ZONE_LAYOUT_VERSION, ZoneLayoutViewState, ZonePanelViewState,
    ZoneViewState,
};
pub use replica::{WorkbenchReplica, WorkbenchWritePlan};
pub use session::{
    SessionViewConnection, SessionViewEvent, SessionViewEvents, SessionViewSnapshot,
};
pub use tab::TabRef;
pub use version::{VersionedViewState, ViewUpdateError};
pub use workspace_view::{
    ConversationViewState, SharedDocumentView, SharedWorkspaceView, ViewBindingState,
    ViewScopeState, WorkbenchViewState, WorkspaceDocumentView, WorkspaceView,
};

/// 表示状態の正本と、競合時に保持された現在値。
pub enum WorkbenchUpdate {
    Updated(VersionedViewState),
    Conflict(VersionedViewState),
}

/// Client側からHostの作業状態を扱う境界。呼び出しはUIスレッド外で行う。
pub trait WorkbenchConnection: Send + Sync {
    fn get(
        &self,
        workspace: &crate::editor_core::WorkspaceId,
    ) -> Result<VersionedViewState, String>;
    fn update(
        &self,
        workspace: &crate::editor_core::WorkspaceId,
        expected: u64,
        view: ConversationViewState,
    ) -> Result<WorkbenchUpdate, String>;
    fn subscribe(
        &self,
        workspace: &crate::editor_core::WorkspaceId,
    ) -> Result<Box<dyn WorkbenchSubscription>, String>;
}

/// 通知が欠落または切断した場合はエラーとし、Clientが正本を再取得する。
pub trait WorkbenchSubscription: Send {
    fn recv_timeout(&mut self, timeout: std::time::Duration) -> Result<Option<u64>, String>;
}
