//! Host と Client が共有する、通信・画面・OS に依存しない値・ドメイン規則・port。
//!
//! 個々の領域はクレートではなくモジュールで分割する。状態の所有者や実行ロジックは
//! 持たず、GPUI・通信・外部プロセスの具体実装へ依存しない。

pub mod app_identity;
pub mod document;
pub mod editor_core;
pub mod extension_ui;
pub mod language;
pub mod localization;
pub mod process;
pub mod project;
pub mod settings;
pub mod terminal;
pub mod terminal_session_api;
pub mod text;
pub mod workbench;
pub mod workspace;
