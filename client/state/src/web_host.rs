//! Hostへ接続し、GPUI UIの同期Clientへローカル複製を提供する。
//!
//! 読み取りは複製から即座に返し、書き込みは複製へ反映してHostへ非同期送信する。
//! Hostが拒否した場合は正本を取得し直し、次のsnapshotでUIへ反映する。

mod backend;
mod cache;
mod config;
mod conversation;
mod documents;
mod extension_events;
pub(crate) mod extension_terminal;
mod extensions;
mod repository;
mod search;
mod session;
mod switch;
mod transport;

pub use backend::WebBackend;
pub use config::{ConnectionInfo, HostConfig, WorkspaceChoice, connect};
pub use conversation::{restore_snapshot, restore_view};
pub use extension_events::extension_events;
pub use extension_terminal::ExtensionTerminalBackend;
pub use extensions::{
    bind_extension_contributions, can_manage_extensions, dispatch_extension,
    extension_capabilities, extension_contributions, set_extension_capability,
    set_extension_enabled,
};
pub use session::{
    begin_local_session_view, bind_workbench_watch, close_session_view, connection_generation,
    connection_info, document_changes, initial_path, publish_session_view, resync_session_view,
    session_view_changes, session_view_watch, workbench_changes,
};
pub use switch::{finish_workspace_switch, rollback_workspace_switch, switch_workspace};

pub use crate::web_replica::ROOT;
pub use client_core::browser_endpoint::WebTransportEndpoint;

/// 子モジュールが `super::` 経由で共有する接続状態。
use extensions::disconnect_extensions;
use session::{BACKEND, DRAINING, SESSION_VIEW, SWITCHING, api_workspace, bound_workbench_watch};
use transport::request;

const MAX_PRELOAD_BYTES: usize = 2 * 1024 * 1024;
