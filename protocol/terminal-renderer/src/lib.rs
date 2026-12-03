//! Host と Client が共有する Terminal の画面モデル。
//!
//! Host は PTY 出力を [`TerminalEngine`] で差分へ変換し、Client は
//! [`portable::Renderer`] を wasm でも利用できる。どちらも PTY や Host の
//! セッションを所有せず、`protocol_types::terminal` の値だけを組み立てる。

#[cfg(not(target_arch = "wasm32"))]
mod engine;
#[cfg(not(target_arch = "wasm32"))]
pub use engine::{TerminalEngine, normalized_size};

pub mod portable;
