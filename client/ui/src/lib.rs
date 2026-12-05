mod app;
pub mod composition;
#[cfg(target_family = "wasm")]
extern crate gpui_preview as gpui;
pub(crate) use client_runtime::client_adapter;
pub(crate) use client_shell::commands;
mod desktop;
// 開発時のみ使う Inspector・診断 UI。crate 内の module として持ち、
// 他領域のソースを #[path] で読み込まない。
#[cfg(all(debug_assertions, not(target_family = "wasm")))]
mod devtools;
mod entry;
#[cfg(not(target_family = "wasm"))]
pub(crate) use client_runtime::extension_loading;
mod features;
pub(crate) use client_ui_kit::gpui_compat;
#[cfg(all(feature = "hot-reload", debug_assertions))]
mod hot_reload;
pub mod keymap;
mod root;
pub(crate) use client_shell as shell;
pub(crate) use client_ui_kit::time;
pub(crate) use client_ui_kit::timer;
pub mod web_bridge;
pub(crate) use client_shell::workbench;

pub(crate) use client_ui_kit::components;
pub(crate) use desktop::window_host;

pub use app::{ConnectionIdentity, DesktopServices, InitialView, UpdaterHandle, WorkspaceOption};
#[cfg(not(target_family = "wasm"))]
pub use app::{
    desktop_application, init_tracing, initialize, on_last_window_closed, open_desktop_window,
};
#[cfg(target_family = "wasm")]
pub use entry::web_fonts;
pub use entry::{application_assets, boot};
