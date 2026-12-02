//! State 診断機能。
//!
//! Snowfairy 内部の現在状態を DevTool State タブで読み取り専用で確認する。

pub(crate) mod snapshot;
pub(crate) mod store;

use gpui::App;

pub(crate) fn init(cx: &mut App) {
    store::init(cx);
}
