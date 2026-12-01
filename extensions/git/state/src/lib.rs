//! Git 拡張の Client 実装。
//!
//! Session の状態と操作を所有する。

pub mod client;
mod extension;

pub use client::{GitDiffSelection, GitSession};
pub use extension::{ExtensionGit, GitEventStream, GitHost};
