mod center;
pub(super) mod controls;
mod left;
mod menu;
mod menu_actions;
mod right;
mod top_bar;

use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderPopup {
    Main,
    Workspace,
    Settings,
}

impl Shell {
    /// Composes the persistent application header. Window controls are rendered by the
    /// independent overlay, not inside this bar.
    pub(super) fn render_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        crate::chrome::bare_title_bar(self.render_app_header(window, cx), cx)
            .debug_selector(|| "app-header".into())
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    let surface = protocol_types::extension_ui::ChromeSurface::TopBar;
                    this.open_chrome_customizer(surface, cx);
                }),
            )
    }

    /// Renders the application header sections, or only the workspace title in detached windows.
    fn render_app_header(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let header = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .p(tokens::spacing::GAP)
            .when(self.detached, |header| {
                header.child(format!(
                    "{} — {}",
                    protocol_types::app_identity::DESKTOP.display_name,
                    self.session.display_name()
                ))
            })
            .when(!self.detached, |header| {
                header
                    .child(self.render_header_left(window, cx))
                    .child(self.render_header_center(window, cx))
                    .child(self.render_header_right(window, cx))
            });
        // 独立オーバーレイのボタンと重ならないよう、右端だけ空ける。
        #[cfg(any(target_os = "windows", target_os = "linux"))]
        let header = header.pr(tokens::size::WINDOW_CONTROL_WIDTH * 3.0);
        header
    }
}
