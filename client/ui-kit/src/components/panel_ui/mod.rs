//! パネル内 UI ツリーの共有描画器。
//!
//! 内部機能と外部拡張は同じ `PanelUi` / `UiState` を渡す。ノードごとの
//! 個別描画コードはここへ集約し、機能側は状態とアクションだけを持つ。

mod render;

pub use render::panel_ui;

#[cfg(test)]
mod tests;
