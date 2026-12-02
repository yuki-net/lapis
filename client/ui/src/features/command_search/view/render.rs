use super::text_element::SearchTextElement;
use super::*;

impl Render for QuickSearch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let keymap = crate::keymap::KeymapRegistry::active(cx);
        let rows = self
            .matches
            .iter()
            .cloned()
            .map(|mut item| {
                item.shortcut = keymap.shortcut_label(&item.command);
                item
            })
            .enumerate()
            .collect::<Vec<_>>();
        div()
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .key_context("QuickSearch")
            .track_focus(&self.focus_handle())
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::previous))
            .on_action(cx.listener(Self::next))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::dismiss))
            .when(self.universal, |view| {
                view.child(div().px_2().pt_2().flex().items_center().gap_1().children(
                    SearchCategory::ALL.into_iter().map(|category| {
                        let active = self.category == category;
                        div()
                            .id(category.label())
                            .px_3()
                            .py_1()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .text_size(px(13.))
                            .text_color(theme::colors(cx).text_primary)
                            .when(active, |tab| {
                                tab.bg(theme::colors(cx).button_background_selected)
                            })
                            .when(!active, |tab| {
                                tab.hover(|style| {
                                    style.bg(theme::colors(cx).button_background_hover)
                                })
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_category(category, cx);
                                crate::gpui_compat::focus(window, &this.focus_handle, cx);
                            }))
                            .child(self.t(category.label()))
                    }),
                ))
            })
            .when_some(self.path_title.clone(), |view, title| {
                view.child(div().p_2().child(title))
            })
            .child(
                div()
                    .m_2()
                    .mb_1()
                    .h(px(36.0))
                    .px_2()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(theme::colors(cx).border_default)
                    .bg(theme::colors(cx).background_tertiary)
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor(CursorStyle::IBeam)
                    .text_size(px(13.0))
                    .text_color(theme::colors(cx).text_primary)
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                    .child(
                        div()
                            .text_color(theme::colors(cx).text_secondary)
                            .child(Icon::new(IconName::Search).size(px(16.))),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .child(SearchTextElement { input: cx.entity() }),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .pb_1()
                    .text_size(px(10.0))
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(if self.path_title.is_some() {
                        "Workspaceからの相対path · Enterで確定 · Escで戻る".to_owned()
                    } else if self.universal {
                        self.t(if self.category.available() {
                            "quick-search.actions-only"
                        } else {
                            "quick-search.unavailable"
                        })
                    } else {
                        format!("{} commands · ↑↓ select · Enter run", rows.len())
                    }),
            )
            .child(
                scroll_viewport(
                    "quick-search-results",
                    ScrollAxis::Vertical,
                    &self.results_scroll,
                    div()
                        .px_2()
                        .pb_2()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .when(
                            rows.is_empty()
                                && self.path_title.is_none()
                                && (!self.universal || self.category.available()),
                            |results| {
                                results.child(
                                    div()
                                        .p_3()
                                        .text_size(px(12.0))
                                        .text_color(theme::colors(cx).text_tertiary)
                                        .child(if self.universal {
                                            self.t("quick-search.no-results")
                                        } else {
                                            "No matching commands".to_owned()
                                        }),
                                )
                            },
                        )
                        .children(rows.into_iter().map(|(index, item)| {
                            let command_label = item.command.as_str().to_owned();
                            crate::components::hover_row(("quick-search-result", index), cx)
                                .px_2()
                                .py_2()
                                .bg(if index == self.selected_index {
                                    theme::colors(cx).button_background_selected
                                } else {
                                    theme::colors(cx).background_secondary
                                })
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.execute_index(index, window, cx);
                                }))
                                .child(
                                    div()
                                        .min_w(px(0.0))
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(theme::colors(cx).text_primary)
                                                .child(item.title),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(9.0))
                                                .text_color(theme::colors(cx).text_tertiary)
                                                .child(command_label),
                                        ),
                                )
                                .when(!item.shortcut.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(theme::colors(cx).text_secondary)
                                            .child(item.shortcut),
                                    )
                                })
                        })),
                    cx,
                )
                .h(px(0.0))
                .min_h(px(0.0))
                .flex_1(),
            )
    }
}

impl Focusable for QuickSearch {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
