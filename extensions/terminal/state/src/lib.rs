//! Terminal の Client 状態。
//!
//! Session の操作と拡張の版付き DTO、ネイティブ／Portable の描画器を所有する。
//! `desktop-client` は従来のモジュールパスを保つため再エクスポートする。

pub mod terminal_extension;
mod terminal_session;

pub use terminal_session::{RestoredTerminal, TerminalInputFailure, TerminalSession};
