use super::*;

impl Render for Shell {
    /// Builds the window shell and input handlers, clearing panel drop bounds for the new layout pass.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_content(window, cx)
    }
}

impl Shell {
    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.shell
            .layout
            .finish_due_closes(ui_kit::time::Instant::now());
        self.zone_panel_bounds.borrow_mut().clear();
        self.panel_bounds.borrow_mut().clear();
        self.zone_bounds.borrow_mut().clear();
        self.tab_bounds.borrow_mut().clear();
        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(theme::colors(cx).background_primary)
            .text_color(theme::colors(cx).text_primary)
            .track_focus(&self.focus_handle(cx))
            .key_context("Shell")
            .on_action(cx.listener(|this, action: &InvokeCommand, window, cx| {
                this.execute_command(action.0.clone().into(), window, cx);
            }))
            .on_action(cx.listener(Self::open))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::save_as))
            .on_action(cx.listener(Self::new_document))
            .on_action(cx.listener(Self::show_commands))
            .on_action(cx.listener(Self::dismiss))
            .on_action(cx.listener(Self::toggle_preview))
            .on_action(cx.listener(Self::toggle_bottom_zone))
            .on_action(cx.listener(Self::toggle_left_zone))
            .on_action(cx.listener(Self::toggle_right_zone))
            .on_action(cx.listener(Self::toggle_assistant))
            .on_key_down(cx.listener(Self::tool_picker_key_down))
            .on_key_down(cx.listener(Self::settings_menu_key_down))
            .on_key_down(cx.listener(Self::header_menu_key_down))
            .on_key_down(cx.listener(Self::workspace_menu_key_down))
            .on_mouse_move(cx.listener(Self::resize_panels))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.stop_resize(cx)),
            )
            .child(self.tab_drag_events(cx))
            .child(self.render_header(window, cx))
            .child(self.render_main(window, cx))
            .child(self.render_footer(cx))
            .child(
                div()
                    .absolute()
                    .right(px(16.0))
                    .bottom(px(32.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(
                        cx.global::<ui_kit::notification::Store>()
                            .popups_for(window.window_handle().window_id())
                            .into_iter()
                            .cloned()
                            .map(|event| {
                                let id = event.id;
                                ui_kit::components::floating_panel(
                                    ("notification-popup", id),
                                    SurfaceVariant::Popover,
                                    cx,
                                )
                                .w(px(320.0))
                                .p_3()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(format!(
                                    "{} · {}",
                                    event.severity.label(&self.locale),
                                    event.title
                                ))
                                .child(event.message)
                                .child(
                                    div()
                                        .id(("notification-popup-dismiss", id))
                                        .cursor_pointer()
                                        .child(self.t("notification.close"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.global_mut::<ui_kit::notification::Store>()
                                                .dismiss_popup(id)
                                        })),
                                )
                            }),
                    ),
            )
            .when_some(self.tab_context.clone(), |root, context| {
                root.child(self.render_tab_context(context, cx))
            })
            .when(self.shell.command_palette_open, |root| {
                root.child(self.render_command_palette(cx))
            })
            .when_some(self.shell.tool_picker.clone(), |root, target| {
                root.child(self.render_tool_picker(target, cx))
            })
    }
}
