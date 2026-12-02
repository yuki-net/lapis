//! OS ネイティブの画面座標・window 操作を受け取る境界。
//!
//! 共通 shell は HWND などの OS API を直接扱わない。Desktop の entry が
//! [`NativeWindowAdapter`] を起動時に登録し、未登録の環境（主に wasm）では
//! 座標変換やネイティブ drag preview を行わない。

use std::sync::OnceLock;

use gpui::{Pixels, Point, Size, Window};

use crate::ScreenPoint;

/// Desktop アプリが提供するネイティブ window 操作。
#[derive(Clone, Copy)]
pub struct NativeWindowAdapter {
    pub screen_position: fn(Point<Pixels>, &Window) -> Option<ScreenPoint>,
    pub client_position: fn(&Window, ScreenPoint) -> Option<Point<Pixels>>,
    pub position_window: fn(&Window, ScreenPoint),
    pub is_target: fn(&Window, ScreenPoint) -> bool,
    pub drag_preview_disable_input: fn(&Window),
    pub drag_preview_position: fn(&Window, ScreenPoint),
    pub drag_preview_show: fn(&Window, ScreenPoint, Size<Pixels>),
    pub drag_preview_hide: fn(&Window),
}

static ADAPTER: OnceLock<NativeWindowAdapter> = OnceLock::new();

/// 起動時にネイティブ adapter を登録する。登録済みなら false を返す。
pub fn install(adapter: NativeWindowAdapter) -> bool {
    ADAPTER.set(adapter).is_ok()
}

pub(crate) fn adapter() -> Option<&'static NativeWindowAdapter> {
    ADAPTER.get()
}
