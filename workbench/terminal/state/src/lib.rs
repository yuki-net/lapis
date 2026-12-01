//! Terminal の Client 状態。
//!
//! Session の操作と拡張の版付き DTO、共有する描画器の Client 側接続を所有する。

pub mod terminal_extension;
mod terminal_session;

pub use terminal_session::{RestoredTerminal, TerminalInputFailure, TerminalSession};
