use super::*;

impl Shell {
    pub(in crate::main) fn render_custom_shortcut_picker(
        &self,
        surface: ChromeSurface,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let candidates = self.shortcut_candidates();
        let rows = candidates
            .into_iter()
            .enumerate()
            .map(
                |(index, (label, label_key, resolved_label, command, icon))| {
                    let icon_name = IconName::for_tool(icon.as_str());
                    let icon_id = icon.clone();
                    let row_label = label.clone();
                    let shortcut_label = label_key.clone();
                    let resolved_label = resolved_label.clone();
                    div()
                        .id(("chrome-shortcut-candidate", index))
                        .debug_selector(move || format!("chrome-shortcut-candidate-{index}"))
                        .h(px(28.0))
                        .px_1()
                        .rounded(tokens::radius::MENU_ITEM)
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(tokens::typography::FONT_SM)
                        .hover(|style| style.bg(theme::colors(cx).button_background_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.shell.chrome.add_custom_shortcut(
                                shortcut_label.clone(),
                                resolved_label.clone(),
                                command.clone(),
                                icon_id.clone(),
                                surface,
                            );
                            this.custom_shortcut_picker = None;
                            this.customize_open = true;
                            this.customize_surface = surface;
                            cx.notify();
                        }))
                        .child(Icon::new(icon_name).size(px(12.0)))
                        .child(row_label)
                },
            )
            .collect::<Vec<_>>();
        ui_kit::components::floating_panel("chrome-shortcut-picker", SurfaceVariant::Popover, cx)
            .debug_selector(|| "chrome-shortcut-picker".into())
            .absolute()
            .top(px(70.0))
            .left(relative(0.5))
            .ml(px(-190.0))
            .w(px(380.0))
            .max_h(px(460.0))
            .p(tokens::spacing::SM)
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(tokens::typography::FONT_MD)
                            .child(self.t("chrome.customize.add-shortcut")),
                    )
                    .child(
                        div()
                            .id("chrome-shortcut-picker-close")
                            .cursor(CursorStyle::PointingHand)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.custom_shortcut_picker = None;
                                cx.notify();
                            }))
                            .child(Icon::new(IconName::X).size(px(12.0))),
                    ),
            )
            .child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("chrome.customize.add-shortcut-hint")),
            )
            .child(
                scroll_viewport(
                    "chrome-shortcut-picker-scroll",
                    ScrollAxis::Vertical,
                    &self.scroll_states.chrome_shortcuts(),
                    div().flex().flex_col().gap_1().children(rows),
                    cx,
                )
                .max_h(px(390.0)),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.custom_shortcut_picker = None;
                cx.notify();
            }))
    }
}
