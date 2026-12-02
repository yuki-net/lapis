//! Physical screen coordinates and native window hit testing.
//!
//! OS API の実装は Desktop entry が登録する [`crate::platform::NativeWindowAdapter`]
//! に委譲する。未登録の環境では座標を解決せず、呼び出し側は現在位置を維持する。

use gpui::Window;

use crate::ScreenPoint;

pub fn screen_position(
    position: gpui::Point<gpui::Pixels>,
    window: &Window,
) -> Option<ScreenPoint> {
    let adapter = crate::platform::adapter()?;
    (adapter.screen_position)(position, window)
}

pub fn client_position(window: &Window, point: ScreenPoint) -> Option<gpui::Point<gpui::Pixels>> {
    let adapter = crate::platform::adapter()?;
    (adapter.client_position)(window, point)
}

pub fn position_window(window: &Window, point: ScreenPoint) {
    if let Some(adapter) = crate::platform::adapter() {
        (adapter.position_window)(window, point);
    }
}

pub fn is_target(window: &Window, point: ScreenPoint) -> bool {
    crate::platform::adapter().is_some_and(|adapter| (adapter.is_target)(window, point))
}

/// Tests whether the source window is frontmost at a physical screen point.
pub fn is_source_window(window: &Window, point: ScreenPoint) -> bool {
    is_target(window, point)
}
