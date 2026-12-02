//! Git 拡張の Client 実装。
//!
//! Session の状態と操作を所有する。

pub mod client;
mod extension;

/// Git 拡張の package identity。Host も同じ id を worktree 解決の宛先に固定する。
pub const GIT_EXTENSION_ID: &str = "lapis.git";

pub use client::{GitDiffSelection, GitSession};
pub use extension::{ExtensionGit, GitEventStream, GitHost};
