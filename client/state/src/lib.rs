use std::path::PathBuf;

pub use protocol_types::document::Encoding;
pub use protocol_wire::{
    HostExtension, HostExtensionCapabilitiesResponse, HostExtensionCapability,
    HostExtensionSetCapabilityRequest,
};

mod connection_display;
mod declaration_cache;
mod extension_contributions;
mod extension_dispatch;
#[cfg(any(target_arch = "wasm32", test))]
mod extension_management;
mod notifications;
mod process;
mod settings_resolve;
mod settings_store;
mod update;
mod view_state;
mod web_access;
mod web_control;
mod workbench_sync;
// Session 共有の適用判定は platform 共通。Desktop だけが背景 thread で受信する。
mod session_view;
pub use connection_display::{
    connected_workspace_name, connection_label, host_label, host_name_from_url,
    short_workspace_label, window_title, workspace_label,
};
pub use declaration_cache::{
    DECLARATION_CACHE_TTL_SECONDS, DECLARATION_CACHE_VERSION, DeclarationCache,
    DeclarationCacheRecord, DeclarationCacheRepository, RestoredDeclarations,
};
pub use extension_contributions::{ExtensionContributionSession, ExtensionContributionSnapshot};
pub use extension_dispatch::{ExtensionDispatch, ExtensionDispatchError, ExtensionEventStream};
pub use notifications::{SessionViewHandle, SyncEvent, SyncNotifications};
pub use process::ProcessSession;
pub use protocol_wire::WEB_PAGE_PORT;
pub use session_view::{SessionViewCursor, SessionViewReplica, SessionViewWatch};
#[cfg(not(target_arch = "wasm32"))]
pub use session_view::{SessionViewSession, SessionViewSync};
pub use settings_resolve::{ResolvedSetting, ResolvedSettings};
pub use settings_store::{SettingsModel, SettingsWatch};
pub use update::{UpdateController, UpdateStatus, UpdateWatch};
pub use view_state::{DocumentViewState, WorkspaceStateRepository, WorkspaceViewState};
pub use web_access::{
    PageScheme, WebAccess, WebAddress, WebAddressKind, address_kind_for, is_tailscale_interface,
    split_host_port, split_url,
};
pub use web_control::{HostDevice, WebAccessControl};
pub use workbench_sync::{WorkbenchSync, WorkbenchSyncResult, WorkbenchWatch};

#[cfg(any(target_arch = "wasm32", test))]
mod web_cache;
#[cfg(target_arch = "wasm32")]
pub mod web_host;
#[cfg(any(target_arch = "wasm32", test))]
#[path = "web_host/state.rs"]
mod web_replica;
#[cfg(any(target_arch = "wasm32", test))]
mod web_switch;
#[cfg(any(target_arch = "wasm32", test))]
#[path = "web_host/tree.rs"]
mod web_tree;

mod editor_session;
mod search_session;
mod settings_session;

pub use editor_session::{
    DocumentCloseFailure, DocumentCloseProgress, DocumentCloseStage, DocumentTab, EditorSession,
};
pub use search_session::WorkspaceSearchSession;
pub use settings_session::SettingsSession;

#[cfg(test)]
mod tests;

/// ネイティブダイアログを利用するユースケース側の契約。
pub trait WorkspaceDialog: Send + Sync {
    /// Remoteではnative pickerを使わず、この名前空間内の相対pathを入力する。
    fn path_scope(&self) -> Option<PathBuf> {
        None
    }
    fn choose_workspace_path(&self) -> Option<PathBuf>;
    fn choose_file_path(&self) -> Option<PathBuf> {
        None
    }
    fn choose_save_path(&self, suggested_name: &str) -> Option<PathBuf>;
}

/// Worktree の作業環境を解決する Client 側の port。
///
/// 実装は Git 拡張が持つ。本体は Git の型や状態を知らず、検証済みの
/// Worktree ID から作業ディレクトリを得るだけ。
pub trait WorktreeEnvironments: Send + Sync {
    fn open_worktree(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
        worktree: &protocol_types::editor_core::TaskId,
    ) -> Result<PathBuf, String>;
    fn discard_worktree(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
        worktree: &protocol_types::editor_core::TaskId,
    ) -> Result<(), String>;
}

pub use protocol_types::workspace::WorkspaceRepository;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentAction {
    Completed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentCloseDisposition {
    PreserveChanges,
    DiscardChanges,
}

pub use protocol_types::workbench::{
    ConversationViewState, PanelLayoutViewState, SharedDocumentView, SharedWorkspaceView, TabRef,
    ViewBindingState, ViewScopeState, WorkbenchViewState, WorkspaceView, ZONE_LAYOUT_VERSION,
    ZoneLayoutViewState, ZonePanelViewState, ZoneViewState,
};

mod conversation;
pub use conversation::{
    ConversationRecord, ConversationRepository, ConversationSession, ConversationState,
};
pub use protocol_types::project::{Project, SourceRole};
