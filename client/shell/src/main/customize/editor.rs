use super::*;

impl Shell {
    pub(in crate::main) fn render_chrome_customizer(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.customize_surface;
        let mut surface_row = div().flex().items_center().gap_1();
        for surface in ChromeSurface::ALL {
            let active = surface == selected;
            let label = self.t(surface.label_key());
            surface_row = surface_row.child(
                button(
                    ElementId::Name(format!("chrome-customize-surface-{}", surface.id()).into()),
                    label,
                    ButtonSize::Xs,
                    cx,
                )
                .px_2()
                .when(active, |button| {
                    button.bg(theme::colors(cx).button_background_selected)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.customize_surface = surface;
                    cx.notify();
                })),
            );
        }

        // 左右パネルを閉じていても面へ移せるよう、全バーのドロップ先を常設する。
        let mut destinations = div().flex().items_center().gap_1();
        for surface in ChromeSurface::ALL {
            let label = self.t(surface.label_key());
            destinations = destinations.child(
                div()
                    .id(ElementId::Name(
                        format!("chrome-destination-{}", surface.id()).into(),
                    ))
                    .debug_selector({
                        let id = surface.id();
                        move || format!("chrome-destination-{id}")
                    })
                    .h(px(22.0))
                    .px_2()
                    .rounded(tokens::radius::CONTROL)
                    .border_1()
                    .border_color(theme::colors(cx).border_default)
                    .flex()
                    .items_center()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_secondary)
                    .child(label)
                    .on_drop(
                        cx.listener(move |this, dragged: &DraggedChromeItem, _, cx| {
                            this.drop_chrome_item(dragged, surface, ChromeRegion::End, None, cx);
                        }),
                    ),
            );
        }

        let mut placed = div().flex().flex_col().gap_1();
        let mut placed_empty = true;
        for slot in self.shell.chrome.placed_slots(selected) {
            placed_empty = false;
            let label = self.chrome_slot_label(&slot);
            let icon = self.chrome_slot_icon(&slot);
            let region = self.t(match slot.region {
                ChromeRegion::Start => "chrome.region.start",
                ChromeRegion::Center => "chrome.region.center",
                ChromeRegion::End => "chrome.region.end",
            });
            let drag = DraggedChromeItem {
                id: slot.id.clone(),
            };
            let preview_label = label.clone();
            let drop_id = slot.id.clone();
            let surface = slot.surface;
            let slot_region = slot.region;
            let hide_id = slot.id.clone();
            let is_custom = matches!(slot.source, ChromeSlotSource::Custom(_));
            let remove_id = slot.id.clone();
            let remove_button = div()
                .id(ElementId::Name(format!("chrome-remove-{}", slot.id).into()))
                .px_1()
                .cursor(CursorStyle::PointingHand)
                .text_size(tokens::typography::FONT_XS)
                .text_color(theme::colors(cx).text_dangerous)
                .hover(|style| style.text_color(theme::colors(cx).text_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.shell.chrome.remove_custom_shortcut(&remove_id) {
                        cx.notify();
                    }
                }))
                .child(self.t("chrome.customize.remove-shortcut"));
            placed = placed.child(
                div()
                    .id(ElementId::Name(format!("chrome-placed-{}", slot.id).into()))
                    .debug_selector({
                        let id = slot.id.clone();
                        move || format!("chrome-placed-{id}")
                    })
                    .h(px(24.0))
                    .px_1()
                    .rounded(tokens::radius::CONTROL)
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor(CursorStyle::OpenHand)
                    .hover(|style| style.bg(theme::colors(cx).button_background_hover))
                    .on_drag(drag, move |_, _, _, cx| {
                        cx.new(|_| ChromeDragPreview {
                            label: preview_label.clone(),
                        })
                    })
                    .on_drop(
                        cx.listener(move |this, dragged: &DraggedChromeItem, _, cx| {
                            this.drop_chrome_item(
                                dragged,
                                surface,
                                slot_region,
                                Some(&drop_id),
                                cx,
                            );
                        }),
                    )
                    .child(Icon::new(icon).size(px(12.0)))
                    .child(div().flex_1().truncate().child(label))
                    .child(
                        div()
                            .text_size(tokens::typography::FONT_XS)
                            .text_color(theme::colors(cx).text_tertiary)
                            .child(region),
                    )
                    .child(
                        div()
                            .id(ElementId::Name(format!("chrome-hide-{}", slot.id).into()))
                            .cursor(CursorStyle::PointingHand)
                            .text_color(theme::colors(cx).text_secondary)
                            .hover(|style| style.text_color(theme::colors(cx).text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.hide_chrome_item(&hide_id, cx);
                            }))
                            .child(Icon::new(IconName::X).size(px(10.0))),
                    )
                    .when(is_custom, |row| row.child(remove_button)),
            );
        }
        if placed_empty {
            placed = placed.child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("chrome.customize.empty-surface")),
            );
        }

        let mut palette = div()
            .id("chrome-palette")
            .debug_selector(|| "chrome-palette".into())
            .min_h(px(36.0))
            .p_1()
            .rounded(tokens::radius::CONTROL)
            .border_1()
            .border_color(theme::colors(cx).border_default)
            .flex()
            .flex_col()
            .gap_1()
            .on_drop(cx.listener(|this, dragged: &DraggedChromeItem, _, cx| {
                this.hide_chrome_item(&dragged.id, cx);
            }));
        let mut palette_empty = true;
        for slot in self.shell.chrome.hidden_slots() {
            palette_empty = false;
            let label = self.chrome_slot_label(&slot);
            let icon = self.chrome_slot_icon(&slot);
            let drag = DraggedChromeItem {
                id: slot.id.clone(),
            };
            let preview_label = label.clone();
            let show_id = slot.id.clone();
            let is_custom = matches!(slot.source, ChromeSlotSource::Custom(_));
            let remove_id = slot.id.clone();
            let remove_button = div()
                .id(ElementId::Name(
                    format!("chrome-palette-remove-{}", slot.id).into(),
                ))
                .px_1()
                .cursor(CursorStyle::PointingHand)
                .text_size(tokens::typography::FONT_XS)
                .text_color(theme::colors(cx).text_dangerous)
                .hover(|style| style.text_color(theme::colors(cx).text_primary))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.shell.chrome.remove_custom_shortcut(&remove_id) {
                        cx.notify();
                    }
                }))
                .child(self.t("chrome.customize.remove-shortcut"));
            palette = palette.child(
                div()
                    .id(ElementId::Name(
                        format!("chrome-palette-{}", slot.id).into(),
                    ))
                    .debug_selector({
                        let id = slot.id.clone();
                        move || format!("chrome-palette-{id}")
                    })
                    .h(px(24.0))
                    .px_1()
                    .rounded(tokens::radius::CONTROL)
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor(CursorStyle::OpenHand)
                    .hover(|style| style.bg(theme::colors(cx).button_background_hover))
                    .on_drag(drag, move |_, _, _, cx| {
                        cx.new(|_| ChromeDragPreview {
                            label: preview_label.clone(),
                        })
                    })
                    .child(Icon::new(icon).size(px(12.0)))
                    .child(div().flex_1().truncate().child(label))
                    .child(
                        div()
                            .id(ElementId::Name(format!("chrome-show-{}", slot.id).into()))
                            .cursor(CursorStyle::PointingHand)
                            .text_color(theme::colors(cx).text_secondary)
                            .hover(|style| style.text_color(theme::colors(cx).text_primary))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.show_chrome_item(&show_id, cx);
                            }))
                            .child("＋"),
                    )
                    .when(is_custom, |row| row.child(remove_button)),
            );
        }
        if palette_empty {
            palette = palette.child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("chrome.customize.palette-empty")),
            );
        }

        let mut tab_display = div().flex().items_center().gap_1();
        for display in TabDisplay::ALL {
            let active = self.shell.chrome.tab_display() == display;
            tab_display = tab_display.child(
                button(
                    ElementId::Name(format!("chrome-tab-display-{}", display.label_key()).into()),
                    self.t(display.label_key()),
                    ButtonSize::Xs,
                    cx,
                )
                .px_2()
                .when(active, |button| {
                    button.bg(theme::colors(cx).button_background_selected)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shell.chrome.set_tab_display(display);
                    cx.notify();
                })),
            );
        }

        let mut columns = div().flex().items_center().gap_1();
        for sidebar in [SidebarColumns::One, SidebarColumns::Two] {
            let active = self.shell.chrome.sidebar_columns() == sidebar;
            columns = columns.child(
                button(
                    ElementId::Name(format!("chrome-sidebar-{}", sidebar.label_key()).into()),
                    self.t(sidebar.label_key()),
                    ButtonSize::Xs,
                    cx,
                )
                .px_2()
                .when(active, |button| {
                    button.bg(theme::colors(cx).button_background_selected)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shell.chrome.set_sidebar_columns(sidebar);
                    cx.notify();
                })),
            );
        }

        let surface = selected;
        client_ui_kit::components::floating_panel("chrome-customizer", SurfaceVariant::Popover, cx)
            .debug_selector(|| "chrome-customizer".into())
            .absolute()
            .top(px(49.0))
            .left(relative(0.5))
            .ml(px(-180.0))
            .w(px(360.0))
            .max_h(px(480.0))
            .p(tokens::spacing::SM)
            .flex()
            .flex_col()
            .gap_1()
            .text_size(tokens::typography::FONT_SM)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(tokens::typography::FONT_MD)
                            .child(self.t("chrome.customize.title")),
                    )
                    .child(
                        div()
                            .id("chrome-customize-close")
                            .cursor(CursorStyle::PointingHand)
                            .text_color(theme::colors(cx).text_secondary)
                            .hover(|style| style.text_color(theme::colors(cx).text_primary))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_chrome_customizer(cx);
                            }))
                            .child(Icon::new(IconName::X).size(px(12.0))),
                    ),
            )
            .child(surface_row)
            .child(destinations)
            .child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("chrome.customize.hint")),
            )
            .child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_secondary)
                    .child(self.t("chrome.customize.placed")),
            )
            .child(
                scroll_viewport(
                    "chrome-customizer-placed",
                    ScrollAxis::Vertical,
                    &self.scroll_states.chrome_customizer(),
                    placed,
                    cx,
                )
                .max_h(px(220.0)),
            )
            .child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_secondary)
                    .child(self.t("chrome.customize.palette")),
            )
            .child(
                scroll_viewport(
                    "chrome-customizer-palette",
                    ScrollAxis::Vertical,
                    &self.scroll_states.chrome_palette(),
                    palette,
                    cx,
                )
                .max_h(px(150.0)),
            )
            .child(
                div()
                    .mt_1()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_secondary)
                    .child(self.t("chrome.customize.tab-display")),
            )
            .child(tab_display)
            .child(
                div()
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(theme::colors(cx).text_secondary)
                    .child(self.t("chrome.customize.sidebar-columns")),
            )
            .child(columns)
            .child(
                div()
                    .mt_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        button(
                            "chrome-add-custom-shortcut",
                            self.t("chrome.customize.add-shortcut"),
                            ButtonSize::Xs,
                            cx,
                        )
                        .debug_selector(|| "chrome-add-custom-shortcut".into())
                        .px_2()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_custom_shortcut_picker(surface, cx);
                        })),
                    )
                    .child(
                        button(
                            "chrome-reset-layout",
                            self.t("chrome.customize.reset"),
                            ButtonSize::Xs,
                            cx,
                        )
                        .px_2()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.shell.chrome.reset_slots();
                            cx.notify();
                        })),
                    ),
            )
    }
}
