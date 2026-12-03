//! Root・Detached・Inspectorが共有するWindow chrome。タブや終了判断は呼出側が所有する。
//!
//! メイン画面のウィンドウ操作ボタンはヘッダーへ埋め込まず、[`window_controls_overlay`]
//! が独立して右上へ描画する。ヘッダー非表示時はこのオーバーレイだけをホバーで出す。

use client_ui_kit::{theme, tokens};
use gpui::{App, ClickEvent, Div, IntoElement, Window, div, prelude::*};

#[cfg(any(target_os = "windows", target_os = "linux"))]
use gpui::WindowControlArea;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use gpui::px;

pub mod declaration;
pub(crate) mod state;

pub use state::ChromeState;

pub fn title_bar(
    content: impl IntoElement,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &gpui::App,
) -> Div {
    let region = div()
        .h(tokens::size::TITLE_BAR_HEIGHT)
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .bg(theme::colors(cx).background_primary);
    // 左・content・右の組み立ては共通に保ち、両端への追加と属性付けだけをプラットフォーム別関数へ分ける。
    platform_title_bar(region, content, close, cx)
}

/// メイン画面用。ウィンドウ操作ボタンを内包せず、ドラッグ領域だけを付ける。
pub fn bare_title_bar(content: impl IntoElement, cx: &gpui::App) -> Div {
    let region = div()
        .h(tokens::size::TITLE_BAR_HEIGHT)
        .w_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .bg(theme::colors(cx).background_primary);
    bare_platform_title_bar(region, content, cx)
}

/// macOS のネイティブ traffic lights がタイトルバー左端に占有する幅。
/// 現行の見た目を維持するため値を変えない（見直しは Mac 実機での確認が必要）。
#[cfg(target_os = "macos")]
const MACOS_TRAFFIC_LIGHTS_INSET: gpui::Pixels = px(80.);

/// macOS 用。ネイティブ traffic lights の左 spacer だけを足す。Windows / Linux / Web では使わない。
#[cfg(target_os = "macos")]
fn platform_title_bar(
    region: Div,
    content: impl IntoElement,
    _close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    _cx: &gpui::App,
) -> Div {
    region
        .child(div().w(MACOS_TRAFFIC_LIGHTS_INSET).flex_shrink_0())
        .child(content)
}

/// Windows 用。自前のウィンドウボタンと Drag 領域を足す。macOS / Linux / Web には出さない。
#[cfg(target_os = "windows")]
fn platform_title_bar(
    region: Div,
    content: impl IntoElement,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &gpui::App,
) -> Div {
    region
        .child(content)
        .child(controls::window_controls(close, cx))
        .window_control_area(WindowControlArea::Drag)
}

/// メイン画面用。Windows は content 全体をドラッグ領域にする。
#[cfg(target_os = "windows")]
fn bare_platform_title_bar(region: Div, content: impl IntoElement, _cx: &gpui::App) -> Div {
    region
        .child(content)
        .window_control_area(WindowControlArea::Drag)
}

/// メイン画面用。Linux は content 全体のドラッグ開始でウィンドウを動かす。
#[cfg(target_os = "linux")]
fn bare_platform_title_bar(region: Div, content: impl IntoElement, _cx: &gpui::App) -> Div {
    region
        .child(content)
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.start_window_move()
        })
}

/// メイン画面用。macOS はネイティブ traffic lights の左 spacer だけを足す。
#[cfg(target_os = "macos")]
fn bare_platform_title_bar(region: Div, content: impl IntoElement, _cx: &gpui::App) -> Div {
    region
        .child(div().w(MACOS_TRAFFIC_LIGHTS_INSET).flex_shrink_0())
        .child(content)
}

/// メイン画面用。Web とその他はブラウザーの chrome に任せる。
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn bare_platform_title_bar(region: Div, content: impl IntoElement, _cx: &gpui::App) -> Div {
    region.child(content)
}

/// Linux 用。自前のウィンドウボタンと start_window_move を足す。macOS / Windows / Web には出さない。
#[cfg(target_os = "linux")]
fn platform_title_bar(
    region: Div,
    content: impl IntoElement,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &gpui::App,
) -> Div {
    region
        .child(content)
        .child(controls::window_controls(close, cx))
        .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
            window.start_window_move()
        })
}

/// Web（wasm）とその他の OS 用。ブラウザー側の chrome がウィンドウを提供するため、意図的に何もしない。
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn platform_title_bar(
    region: Div,
    content: impl IntoElement,
    _close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    _cx: &gpui::App,
) -> Div {
    region.child(content)
}

/// 右上へ独立して置くウィンドウ操作オーバーレイ。
///
/// ヘッダー表示中は常に出す。ヘッダー非表示時は高さ 8px のホバー領域だけを残し、
/// ホバーで `mounted` になったときだけボタンを描画する。バー側の閉じアニメーション
/// とは独立して、この要素自身はアンマウントできる。
#[cfg(any(target_os = "windows", target_os = "linux"))]
pub fn window_controls_overlay(
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    top_bar_visible: bool,
    opacity: f32,
    mounted: bool,
    on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    cx: &App,
) -> gpui::AnyElement {
    let height = if top_bar_visible || mounted {
        tokens::size::TITLE_BAR_HEIGHT
    } else {
        px(8.0)
    };
    let overlay = div()
        .id("window-controls-overlay")
        .absolute()
        .top(px(0.0))
        .right(px(0.0))
        .h(height)
        .w(tokens::size::WINDOW_CONTROL_WIDTH * 3.0)
        .flex()
        .items_center()
        .justify_end()
        .on_hover(on_hover);
    // ヘッダー非表示時も、上部バンドからウィンドウを移動できるようにする。
    let overlay = if top_bar_visible {
        overlay
    } else {
        window_drag_band(overlay)
    };
    overlay
        .when(mounted, |overlay| {
            overlay.child(
                controls::window_controls(close, cx)
                    .opacity(opacity)
                    .h(tokens::size::TITLE_BAR_HEIGHT),
            )
        })
        .into_any_element()
}

#[cfg(target_os = "windows")]
fn window_drag_band(overlay: gpui::Stateful<Div>) -> gpui::Stateful<Div> {
    overlay.window_control_area(WindowControlArea::Drag)
}

#[cfg(target_os = "linux")]
fn window_drag_band(overlay: gpui::Stateful<Div>) -> gpui::Stateful<Div> {
    overlay.on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
        window.start_window_move()
    })
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn window_controls_overlay(
    _close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    _top_bar_visible: bool,
    _opacity: f32,
    _mounted: bool,
    _on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static,
    _cx: &App,
) -> gpui::AnyElement {
    div().into_any_element()
}

/// Windows / Linux 用の自前ウィンドウボタン。macOS はネイティブ traffic lights、Web はブラウザーの
/// chrome がウィンドウを提供するため、このモジュールは Windows / Linux のビルドでだけコンパイルする。
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod controls {
    use super::*;

    #[derive(Clone, Copy)]
    enum WindowControlIconName {
        Minimize,
        Maximize,
        Close,
    }

    impl WindowControlIconName {
        fn icon_name(self) -> client_ui_kit::components::IconName {
            match self {
                Self::Minimize => client_ui_kit::components::IconName::Minus,
                Self::Maximize => client_ui_kit::components::IconName::Square,
                Self::Close => client_ui_kit::components::IconName::X,
            }
        }
    }

    /// ネイティブのウィンドウ操作ボタン用 Lucide アイコン。
    ///
    /// 色は共通の `Icon` コンポーネントが有効テーマから解決する。
    #[derive(IntoElement)]
    struct WindowControlIcon {
        name: WindowControlIconName,
    }

    impl WindowControlIcon {
        const fn new(name: WindowControlIconName) -> Self {
            Self { name }
        }
    }

    impl gpui::RenderOnce for WindowControlIcon {
        fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
            div()
                .size_4()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme::colors(cx).text_secondary)
                .child(client_ui_kit::components::Icon::new(self.name.icon_name()))
        }
    }

    pub(super) fn window_controls(
        close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &gpui::App,
    ) -> Div {
        div()
            .h_full()
            .w(tokens::size::WINDOW_CONTROL_WIDTH * 3.)
            .flex_shrink_0()
            .flex()
            .items_center()
            .child(
                window_control_button(
                    "window-minimize",
                    WindowControlIconName::Minimize,
                    WindowControlArea::Min,
                    false,
                    cx,
                )
                .on_click(|_, window, _| window.minimize_window()),
            )
            .child(
                window_control_button(
                    "window-maximize",
                    WindowControlIconName::Maximize,
                    WindowControlArea::Max,
                    false,
                    cx,
                )
                .on_click(|_, window, _| window.zoom_window()),
            )
            .child(
                window_control_button(
                    "window-close",
                    WindowControlIconName::Close,
                    WindowControlArea::Close,
                    true,
                    cx,
                )
                .on_click(close),
            )
    }

    fn window_control_button(
        id: &'static str,
        icon: WindowControlIconName,
        area: WindowControlArea,
        close: bool,
        cx: &gpui::App,
    ) -> gpui::Stateful<Div> {
        div()
            .id(id)
            .h_full()
            .w(tokens::size::WINDOW_CONTROL_WIDTH)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .window_control_area(area)
            .text_color(theme::colors(cx).text_secondary)
            .hover(move |style| {
                if close {
                    style
                        .bg(theme::colors(cx).danger_background)
                        .text_color(theme::colors(cx).text_primary)
                } else {
                    style
                        .bg(theme::colors(cx).button_background_hover)
                        .text_color(theme::colors(cx).text_primary)
                }
            })
            .active(|style| style.bg(theme::colors(cx).button_background_selected))
            .child(WindowControlIcon::new(icon))
    }
}
