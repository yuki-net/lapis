//! パネル内 UI ツリーの共有描画器。
//!
//! 内部機能と外部拡張は同じ `PanelUi` / `UiState` を渡す。ノードごとの
//! 個別描画コードはここへ集約し、機能側は状態とアクションだけを持つ。

mod dialog;
mod menu;
mod render;

pub use dialog::PanelDialog;
pub use menu::panel_menu_entries;
pub use render::{PanelUiInputs, panel_ui, panel_ui_with_inputs};

#[cfg(test)]
mod tests;
