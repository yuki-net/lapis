use gpui::{App, Context, IntoElement, Render, Window, div, prelude::*, px};

/// Visual-only tab preview used in the source drag overlay and the Windows ghost window.
pub struct DragPreview {
    label: String,
    visible: bool,
    icon: Option<client_ui_kit::components::FileIconId>,
    pinned: bool,
    size: gpui::Size<gpui::Pixels>,
    offset: gpui::Point<gpui::Pixels>,
}

impl DragPreview {
    pub fn new(
        label: String,
        icon: Option<client_ui_kit::components::FileIconId>,
        pinned: bool,
        size: gpui::Size<gpui::Pixels>,
        offset: gpui::Point<gpui::Pixels>,
        visible: bool,
    ) -> Self {
        Self {
            label,
            icon,
            pinned,
            size,
            offset,
            visible,
        }
    }
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible {
            return div().size(px(0.0));
        }
        div()
            .relative()
            .left(self.offset.x)
            .top(self.offset.y)
            .w(self.size.width)
            .h(self.size.height)
            .flex()
            .items_center()
            .px(px(4.0))
            .gap(px(3.0))
            .rounded(client_ui_kit::tokens::radius::CONTROL)
            .bg(client_ui_kit::theme::colors(cx).button_background_focused)
            .border_1()
            .border_color(client_ui_kit::theme::colors(cx).button_border_focused)
            .text_color(client_ui_kit::theme::colors(cx).text_primary)
            .text_size(client_ui_kit::tokens::typography::FONT_SM)
            .when_some(self.icon, |tab, icon| {
                tab.child(client_ui_kit::components::FileIcon::new(icon).size(px(12.)))
            })
            .child(
                div()
                    .min_w(px(0.))
                    .flex_1()
                    .truncate()
                    .child(self.label.clone()),
            )
            .when(!self.pinned, |tab| {
                tab.child(
                    client_ui_kit::components::Icon::new(client_ui_kit::components::IconName::X)
                        .size(px(9.)),
                )
            })
    }
}

/// Opens a short-lived, non-activating native preview on Windows.
#[cfg(target_os = "windows")]
pub fn open(
    label: &str,
    icon: Option<client_ui_kit::components::FileIconId>,
    pinned: bool,
    size: gpui::Size<gpui::Pixels>,
    position: gpui::Point<gpui::Pixels>,
    source: &Window,
    cx: &mut App,
) -> Option<gpui::AnyWindowHandle> {
    let point = crate::screen::screen_position(position, source)?;
    let bounds = gpui::Bounds::centered(None, size, cx);
    let handle = cx
        .open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                titlebar: None,
                focus: false,
                show: false,
                kind: gpui::WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: gpui::WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| {
                    DragPreview::new(
                        label.to_owned(),
                        icon,
                        pinned,
                        size,
                        gpui::point(px(0.), px(0.)),
                        true,
                    )
                })
            },
        )
        .ok()?;
    let handle: gpui::AnyWindowHandle = handle.into();
    handle
        .update(cx, |_, window, _| {
            platform::disable_input(window);
            platform::show(window, point, size)
        })
        .ok()?;
    Some(handle)
}

/// Leaves the in-window GPUI drag preview available on platforms without the native ghost window.
#[cfg(not(target_os = "windows"))]
pub fn open(
    _: &str,
    _: Option<client_ui_kit::components::FileIconId>,
    _: bool,
    _: gpui::Size<gpui::Pixels>,
    _: gpui::Point<gpui::Pixels>,
    _: &Window,
    _: &mut App,
) -> Option<gpui::AnyWindowHandle> {
    None
}

/// Moves the native preview without activating it or taking mouse capture from the source.
pub fn position(window: &Window, point: crate::ScreenPoint) {
    platform::position(window, point);
}

/// Hides the preview before resolving the drop target, then schedules its GPUI window for removal.
pub fn close(window: &mut Window) {
    platform::hide(window);
    window.remove_window();
}

mod platform {
    use super::*;

    // OS ネイティブの操作は Desktop entry が登録した adapter に委譲する。
    #[cfg(target_os = "windows")]
    pub(super) fn disable_input(window: &Window) {
        if let Some(adapter) = crate::platform::adapter() {
            (adapter.drag_preview_disable_input)(window);
        }
    }

    pub(super) fn position(window: &Window, point: crate::ScreenPoint) {
        if let Some(adapter) = crate::platform::adapter() {
            (adapter.drag_preview_position)(window, point);
        }
    }

    #[cfg(target_os = "windows")]
    pub(super) fn show(window: &Window, point: crate::ScreenPoint, size: gpui::Size<gpui::Pixels>) {
        if let Some(adapter) = crate::platform::adapter() {
            (adapter.drag_preview_show)(window, point, size);
        }
    }

    pub(super) fn hide(window: &Window) {
        if let Some(adapter) = crate::platform::adapter() {
            (adapter.drag_preview_hide)(window);
        }
    }
}
