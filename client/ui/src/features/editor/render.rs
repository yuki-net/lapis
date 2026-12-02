use super::*;

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let read_only = self.is_read_only();
        let lease = self.owner.clone().map(|owner| {
            let is_owner = self.is_owner;
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .bg(theme::colors(cx).background_tertiary)
                .text_size(px(11.0))
                .text_color(theme::colors(cx).text_secondary)
                .child(if is_owner {
                    format!("編集中: {owner}（このSession）")
                } else {
                    format!("編集中: {owner}")
                })
                .when(is_owner, |bar| {
                    bar.child(
                        crate::components::action_button("編集権を解放", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.release_lease(cx))),
                    )
                })
                .when(!is_owner, |bar| {
                    bar.child(
                        crate::components::action_button("編集権を取得", true, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.claim_lease(cx))),
                    )
                })
        });
        let content = div()
            .relative()
            .min_w_full()
            .min_h_full()
            .w(px(self.content_width()))
            .py(px(10.0))
            .cursor(if read_only {
                CursorStyle::Arrow
            } else {
                CursorStyle::IBeam
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::editor_mouse_down))
            .on_mouse_move(cx.listener(Self::editor_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::editor_mouse_up))
            .child(EditorElement {
                editor: cx.entity(),
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(self.recovery, |view| {
                view.child(
                    div()
                        .flex()
                        .gap_1()
                        .child(self.status.clone())
                        .child(
                            crate::components::action_button("Copy draft", false, cx).on_click(
                                cx.listener(|this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        this.session.content_for_save(),
                                    ))
                                }),
                            ),
                        )
                        .child(
                            crate::components::action_button("Recover as new document", true, cx)
                                .on_click(cx.listener(|this, _, _, cx| this.recover_draft(cx))),
                        ),
                )
            })
            .when_some(lease, |view, lease| view.child(lease))
            .track_focus(&self.focus_handle)
            .key_context("Editor")
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_workspace))
            .child(
                scroll_viewport(
                    "source-scroll",
                    ScrollAxis::Both,
                    &self.editor_scroll,
                    content,
                    cx,
                )
                .size_full(),
            )
    }
}
