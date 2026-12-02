use super::*;
use types::extension_ui::ChromeRegion;

impl Shell {
    pub(super) fn render_header_right(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .child(self.render_top_bar_region(ChromeRegion::End, window, cx))
    }
}
