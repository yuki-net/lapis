use super::*;
use types::extension_ui::ChromeRegion;

impl Shell {
    pub(super) fn render_header_left(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(tokens::spacing::XS)
            .child(
                div()
                    .size(tokens::size::BUTTON_XS)
                    .rounded(tokens::radius::CONTROL)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme::colors(cx).text_accent)
                    .text_color(theme::colors(cx).text_primary)
                    .text_size(tokens::typography::FONT_XS)
                    .child("L"),
            )
            .child(self.render_top_bar_region(ChromeRegion::Start, window, cx))
    }
}
