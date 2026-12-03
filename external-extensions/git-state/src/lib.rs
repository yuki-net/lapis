//! Git 拡張の Client 実装。
//!
//! Session の状態と操作を所有する。

pub mod client;
mod extension;

/// Git 拡張の package identity。Host も同じ id を worktree 解決の宛先に固定する。
pub const GIT_EXTENSION_ID: &str = "snowfairy.git";

pub use client::{GitDiffSelection, GitSession};
pub use extension::{
    ExtensionGit, GitEventStream, GitHost, OP_ACTION, OP_CREATE_WORKTREE, OP_DIFF,
    OP_DISCARD_WORKTREE, OP_IMPORT_FILE, OP_REPOSITORIES, OP_STATUS, OP_WORKTREE, OP_WORKTREES,
    TOPIC_REPOSITORIES_CHANGED, TOPIC_STATUS_CHANGED, TOPIC_WORKTREES_CHANGED,
};
