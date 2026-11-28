//! Client 側の処理 runtime。
//!
//! Feature の表示から独立して、Client の状態を worker で直列化し、Host の共有 view と
//! 設定を購読する。`desktop-ui` はこの crate を再エクスポートして従来のパスを保つ。

#[cfg(target_family = "wasm")]
extern crate gpui_preview as gpui;

pub mod client_adapter;
pub mod client_worker;
#[cfg(not(target_family = "wasm"))]
pub mod extension_loading;
pub mod session_view;
pub mod settings_coordinator;
pub mod settings_sources;
