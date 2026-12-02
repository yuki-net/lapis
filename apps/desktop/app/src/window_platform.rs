//! Desktop のネイティブ window 操作。
//!
//! 共通の `client-shell` は OS API を持たず、ここで実装した関数を起動時に
//! adapter として登録する。wasm / 非 Windows では登録せず、共通 shell は
//! 座標変換を行わない。

use client_shell::platform::NativeWindowAdapter;
use client_shell::{ScreenPoint, platform};
use gpui::{Pixels, Point, Size, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
        ScreenToClient,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::EnableWindow,
        WindowsAndMessaging::{
            GA_ROOT, GetAncestor, SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
            SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WindowFromPoint,
        },
    },
};

fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

fn screen_position(position: Point<Pixels>, window: &Window) -> Option<ScreenPoint> {
    let mut point = POINT {
        x: (f32::from(position.x) * window.scale_factor()).round() as i32,
        y: (f32::from(position.y) * window.scale_factor()).round() as i32,
    };
    // 有効な Window handle と、呼出中に生存する POINT のみを渡す。
    unsafe { ClientToScreen(hwnd(window)?, &mut point) }
        .as_bool()
        .then_some(ScreenPoint {
            x: point.x,
            y: point.y,
        })
}

fn client_position(window: &Window, point: ScreenPoint) -> Option<Point<Pixels>> {
    let mut point = POINT {
        x: point.x,
        y: point.y,
    };
    unsafe { ScreenToClient(hwnd(window)?, &mut point) }
        .as_bool()
        .then(|| {
            gpui::point(
                gpui::px(point.x as f32 / window.scale_factor()),
                gpui::px(point.y as f32 / window.scale_factor()),
            )
        })
}

fn position_window(window: &Window, point: ScreenPoint) {
    let Some(handle) = hwnd(window) else {
        return;
    };
    let monitor = unsafe {
        MonitorFromPoint(
            POINT {
                x: point.x,
                y: point.y,
            },
            MONITOR_DEFAULTTONEAREST,
        )
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let (mut dpi_x, mut dpi_y) = (96, 96);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let scale = dpi_x as f32 / 96.;
    let work = info.rcWork;
    let width = ((1000. * scale) as i32).min(work.right - work.left);
    let height = ((700. * scale) as i32).min(work.bottom - work.top);
    let x = (point.x - (80. * scale) as i32).clamp(work.left, work.right - width);
    let y = (point.y - (50. * scale) as i32).clamp(work.top, work.bottom - height);
    let _ = unsafe {
        SetWindowPos(
            handle,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

fn is_target(window: &Window, point: ScreenPoint) -> bool {
    let Some(handle) = hwnd(window) else {
        return false;
    };
    unsafe {
        GetAncestor(
            WindowFromPoint(POINT {
                x: point.x,
                y: point.y,
            }),
            GA_ROOT,
        ) == handle
    }
}

fn drag_preview_disable_input(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        let _ = unsafe { EnableWindow(hwnd, false) };
    }
}

fn drag_preview_position(window: &Window, point: ScreenPoint) {
    let Some(hwnd) = hwnd(window) else { return };
    let size = window.viewport_size();
    let width = (f32::from(size.width) * window.scale_factor()).round() as i32;
    let height = (f32::from(size.height) * window.scale_factor()).round() as i32;
    // 入力を無効化し、移動先をカーソル下で判定する。
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            point.x - width / 2,
            point.y - height / 2,
            0,
            0,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
        )
    };
}

fn drag_preview_show(window: &Window, point: ScreenPoint, size: Size<Pixels>) {
    let Some(hwnd) = hwnd(window) else { return };
    let width = (f32::from(size.width) * window.scale_factor()).round() as i32;
    let height = (f32::from(size.height) * window.scale_factor()).round() as i32;
    // 非表示で作成したウィンドウは、最初の表示時にサイズも指定する。
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            point.x - width / 2,
            point.y - height / 2,
            width,
            height,
            initial_show_flags(),
        )
    };
}

fn initial_show_flags() -> windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS {
    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW
}

fn drag_preview_hide(window: &Window) {
    if let Some(hwnd) = hwnd(window) {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
}

/// 共通 shell に登録する adapter。
pub fn adapter() -> NativeWindowAdapter {
    NativeWindowAdapter {
        screen_position,
        client_position,
        position_window,
        is_target,
        drag_preview_disable_input,
        drag_preview_position,
        drag_preview_show,
        drag_preview_hide,
    }
}

/// Desktop の起動時に一度だけ登録する。
pub fn install() {
    platform::install(adapter());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_show_applies_the_tab_size() {
        let flags = initial_show_flags();
        assert_eq!(flags.0 & SWP_NOSIZE.0, 0);
        assert_ne!(flags.0 & SWP_NOACTIVATE.0, 0);
        assert_ne!(flags.0 & SWP_SHOWWINDOW.0, 0);
    }
}
