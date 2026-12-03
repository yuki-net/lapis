use super::*;
use client_ui_kit::components::{ButtonSize, button};
use protocol_types::extension_ui::{ChromeRegion, ChromeSurface, ChromeWidget};

impl Shell {
    pub(super) fn render_footer(&self, height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "footer".into())
            .h(px(height))
            .w_full()
            .flex_shrink_0()
            .px(tokens::spacing::GAP)
            .flex()
            .items_center()
            .gap(tokens::spacing::XS)
            .child(
                self.render_chrome_region(ChromeSurface::BottomBar, ChromeRegion::Start, cx)
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden(),
            )
            .child(self.render_chrome_region(ChromeSurface::BottomBar, ChromeRegion::Center, cx))
            .child(self.render_chrome_region(ChromeSurface::BottomBar, ChromeRegion::End, cx))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.open_chrome_customizer(ChromeSurface::BottomBar, cx);
                }),
            )
    }

    /// 下部バーのウィジェット。コマンドと同じスロットとして上下左右の面へ移せる。
    pub(super) fn render_chrome_widget(
        &self,
        widget: ChromeWidget,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match widget {
            ChromeWidget::Breadcrumb => self.render_breadcrumb(cx),
            ChromeWidget::Status => self.render_status_widget(cx),
            ChromeWidget::CursorPosition => {
                let (line, column) = self.session.cursor;
                self.footer_button("footer-position", format!("{line}:{column}"), cx)
                    .into_any_element()
            }
            ChromeWidget::LineEnding => self
                .footer_button("footer-line-ending", self.footer_line_ending(), cx)
                .into_any_element(),
            ChromeWidget::Encoding => self
                .footer_button("footer-encoding", self.footer_encoding(), cx)
                .into_any_element(),
        }
    }

    fn render_breadcrumb(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let mut path = div()
            .flex()
            .items_center()
            .gap(tokens::spacing::XS)
            .overflow_hidden();
        for (index, part) in self.footer_path_parts().iter().enumerate() {
            if index > 0 {
                path = path.child(
                    div()
                        .text_color(theme::colors(cx).text_secondary)
                        .child("/"),
                );
            }
            path = path.child(
                button(("footer-path", index), part.clone(), ButtonSize::Xs, cx)
                    .text_size(tokens::typography::FONT_SM),
            );
        }
        path.into_any_element()
    }

    fn render_status_widget(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        div()
            .flex()
            .items_center()
            .gap(tokens::spacing::XS)
            .text_size(tokens::typography::FONT_SM)
            .text_color(theme::colors(cx).text_secondary)
            .child(self.status.clone())
            .when(!self.warning.is_empty(), |row| {
                row.child(
                    div()
                        .text_color(theme::colors(cx).text_warning)
                        .child(self.warning.clone()),
                )
            })
            .into_any_element()
    }

    fn footer_path_parts(&self) -> Vec<String> {
        let Some(path) = self.session.active_path() else {
            return vec!["Untitled".to_owned()];
        };
        let relative = self
            .session
            .workspace_root()
            .and_then(|root| path.strip_prefix(root).ok())
            .unwrap_or(path);
        let parts: Vec<_> = relative
            .components()
            .filter_map(|component| match component {
                std::path::Component::Normal(value) => Some(value.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            vec![self.session.display_name()]
        } else {
            parts
        }
    }

    fn footer_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        cx: &gpui::App,
    ) -> gpui::Stateful<gpui::Div> {
        button(id, label.into(), ButtonSize::Xs, cx).text_size(tokens::typography::FONT_SM)
    }

    fn footer_line_ending(&self) -> &'static str {
        self.session.line_ending
    }

    fn footer_encoding(&self) -> &'static str {
        match self.session.encoding() {
            client_state::Encoding::Utf8 | client_state::Encoding::Utf8Bom => "UTF-8",
            client_state::Encoding::Utf16Le => "UTF-16 LE",
            client_state::Encoding::Utf16Be => "UTF-16 BE",
        }
    }
}
