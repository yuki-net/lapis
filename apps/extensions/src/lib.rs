//! 導入する外部拡張の Client 実装の組み立て。
//!
//! Desktop / Web の entry は個別拡張のクレートを参照しない。拡張の Client 実装を
//! 知るのはこの crate だけで、entry は `client-ui` の継ぎ目へ渡すだけにする。

#[cfg(target_family = "wasm")]
extern crate gpui_preview as gpui;

mod git;
#[cfg(any(target_arch = "wasm32", test))]
mod web;

pub use git::git;
#[cfg(target_arch = "wasm32")]
pub use web::host::web_git;
