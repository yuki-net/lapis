//! Git 拡張の Client 実装。
//!
//! Session の状態と操作を所有する。`desktop-client` は従来のモジュールパス
//! `extensions::git` を保つため再エクスポートする。

pub mod client;

pub use client::{GitDiffSelection, GitSession};
