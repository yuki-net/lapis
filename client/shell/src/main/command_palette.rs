use super::*;

use crate::workbench::{ViewInstanceKey, ViewScope};

impl Shell {
    pub fn render_command_palette(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let mut commands = self
            .feature_registry
            .contributions(UiSlot::CommandPalette)
            .into_iter()
            .enumerate()
            .filter_map(|(index, contribution)| {
                let command = contribution.command.clone()?;
                Some((
                    index,
                    self.locale.resolve(&contribution.title),
                    crate::shortcut_label(cx, &command),
                    command,
                ))
            })
            .collect::<Vec<_>>();
        for (view, command) in self.feature_registry.view_open_commands() {
            if let Some(contribution) = self.feature_registry.declaration(view) {
                commands.push((
                    commands.len(),
                    self.contribution_title(contribution),
                    crate::shortcut_label(cx, command),
                    command.clone(),
                ));
            }
        }

        ui_kit::components::floating_panel(
            "command-palette",
            ui_kit::components::SurfaceVariant::Popover,
            cx,
        )
        .absolute()
        .top(px(49.0))
        .left(relative(0.5))
        .ml(px(-220.0))
        .w(px(440.0))
        .p(tokens::spacing::SM)
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .h(px(31.0))
                .px_2()
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap_2()
                .bg(theme::colors(cx).background_secondary)
                .text_size(px(12.0))
                .text_color(theme::colors(cx).text_secondary)
                .child(ui_kit::components::Icon::new(
                    ui_kit::components::IconName::Search,
                ))
                .child("Commands"),
        )
        .children(
            commands
                .into_iter()
                .map(|(index, label, shortcut, command)| {
                    command_item(index, label, shortcut, cx).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.execute_command(command.clone(), window, cx);
                        },
                    ))
                }),
        )
        .child(
            div()
                .pt_1()
                .px_2()
                .text_size(px(10.0))
                .text_color(theme::colors(cx).text_tertiary)
                .child("Esc で閉じる"),
        )
    }

    pub fn execute_command(
        &mut self,
        command: types::extension_ui::CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command.as_str() {
            id::COMMAND_NEW_DOCUMENT => self.new_document(&New, window, cx),
            id::COMMAND_OPEN_DOCUMENT => self.open_file(window, cx),
            id::COMMAND_SAVE_AS => cx.emit(UiCommand::SaveAs),
            id::COMMAND_UNDO => cx.emit(UiCommand::Undo),
            id::COMMAND_REDO => cx.emit(UiCommand::Redo),
            id::COMMAND_FIND => cx.emit(UiCommand::Find),
            id::COMMAND_FIND_NEXT => cx.emit(UiCommand::FindNext),
            id::COMMAND_FIND_WORKSPACE => cx.emit(UiCommand::FindWorkspace),
            id::COMMAND_SHOW_COMMANDS => cx.emit(UiCommand::QuickSearch),
            id::COMMAND_QUIT => cx.emit(UiCommand::Quit),
            id::COMMAND_OPEN_WORKSPACE => {
                self.shell.command_palette_open = false;
                self.open_project(window, cx);
            }
            id::COMMAND_SAVE_DOCUMENT => {
                self.shell.command_palette_open = false;
                self.save_file(window, cx);
            }
            id::COMMAND_TOGGLE_PREVIEW => self.toggle_preview(&TogglePreview, window, cx),
            id::COMMAND_TOGGLE_BOTTOM_ZONE => {
                self.execute_toggle_zone(ZonePosition::Bottom, window, cx);
            }
            id::COMMAND_TOGGLE_LEFT_ZONE => {
                self.execute_toggle_zone(ZonePosition::Left, window, cx)
            }
            id::COMMAND_TOGGLE_RIGHT_ZONE => {
                self.execute_toggle_zone(ZonePosition::Right, window, cx)
            }
            id::COMMAND_TOGGLE_PANEL_CONTROLS => self.toggle_panel_controls(cx),
            id::COMMAND_TOGGLE_TOP_BAR => {
                self.shell.chrome.toggle_top_bar();
                cx.notify();
            }
            id::COMMAND_TOGGLE_BOTTOM_BAR => {
                self.shell.chrome.toggle_bottom_bar();
                cx.notify();
            }
            id::COMMAND_CUSTOMIZE_CHROME
            | id::COMMAND_CYCLE_TAB_DISPLAY
            | id::COMMAND_TOGGLE_SIDEBAR_COLUMNS => {
                self.customize_chrome_command(&command, cx);
            }
            id::COMMAND_NEW_FOLDER => self.create_new_folder(window, cx),
            id::COMMAND_NEW_WINDOW => self.open_new_window(cx),
            id::COMMAND_CONNECT_HOST => cx.emit(UiCommand::ConnectHost),
            id::COMMAND_CLOSE_PROJECT => self.close_project(window, cx),
            id::COMMAND_CLOSE_WINDOW => cx.emit(UiCommand::CloseWindow),
            id::COMMAND_CUT => self.cut(&Cut, window, cx),
            id::COMMAND_COPY => self.copy(&Copy, window, cx),
            id::COMMAND_PASTE => self.paste(&Paste, window, cx),
            id::COMMAND_OPEN_HEADER_MENU => {
                self.toggle_header_popup(super::header::HeaderPopup::Main, cx);
            }
            id::COMMAND_OPEN_SETTINGS_MENU => {
                self.toggle_header_popup(super::header::HeaderPopup::Settings, cx);
            }
            id::COMMAND_OPEN_SETTINGS_PAGE => self.open_settings_view(cx),
            id::COMMAND_OPEN_QUICK_SEARCH => self.open_quick_search(window, cx),
            id::COMMAND_OPEN_NOTIFICATIONS => {
                self.focus_view_in_zone(
                    ZonePosition::Right,
                    id::VIEW_NOTIFICATIONS.into(),
                    window,
                    cx,
                );
            }
            id::COMMAND_BIND_VIEW_SHARED => {
                self.emit_view_binding(ViewScope::SharedWorkbench, cx);
            }
            id::COMMAND_ACCEPT_REMOTE_WORKBENCH => {
                self.shell.command_palette_open = false;
                cx.emit(UiCommand::AcceptRemoteWorkbench);
            }
            id::COMMAND_RETRY_LOCAL_WORKBENCH => {
                self.shell.command_palette_open = false;
                cx.emit(UiCommand::RetryLocalWorkbench);
            }
            #[cfg(debug_assertions)]
            id::COMMAND_TOGGLE_DEVTOOL => self.toggle_devtool_window(window, cx),
            #[cfg(not(debug_assertions))]
            id::COMMAND_TOGGLE_DEVTOOL => {}
            _ => {
                if let Some(view) = self.feature_registry.view_for_open_command(&command) {
                    self.shell.command_palette_open = false;
                    self.open_new_tab_for_view(view, cx);
                    return;
                }
                self.status = format!("Unknown command: {}", command.as_str());
                cx.notify();
            }
        }
    }

    fn emit_view_binding(&mut self, scope: ViewScope, cx: &mut Context<Self>) {
        let Some(panel) = self
            .shell
            .focused_panel
            .as_ref()
            .and_then(|id| self.shell.layout.panel(id))
        else {
            return;
        };
        let Some(view) = panel
            .active
            .as_ref()
            .and_then(|tab| ViewInstanceKey::new(tab.stable_view_key()))
        else {
            self.status = "所属を変更するViewが選択されていません".into();
            cx.notify();
            return;
        };
        self.shell.command_palette_open = false;
        cx.emit(UiCommand::SetViewBinding { view, scope });
    }
}
