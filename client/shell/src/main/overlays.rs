use super::*;
use crate::chrome::declaration;
use client_ui_kit::components::{Menu, MenuEntry, MenuItemSpec};

impl Shell {
    pub fn render_settings_menu(&self, cx: &mut Context<Self>) -> Menu {
        let entries = declaration::SETTINGS_MENU_ITEMS
            .iter()
            .map(|item| {
                let id = item.id;
                let command = item
                    .command
                    .map(protocol_types::extension_ui::CommandId::new);
                let enabled = item.enabled && command.is_some();
                let spec = MenuItemSpec {
                    id: id.into(),
                    label: self.t(item.label).into(),
                    shortcut: None,
                    icon: Some(IconName::for_tool(item.icon)),
                    enabled,
                    selected: false,
                    indent: 0,
                    tree: None,
                    submenu: false,
                    separator_before: false,
                };
                let action = command.clone();
                MenuEntry::new(spec, cx, |row| {
                    row.debug_selector(move || id.into())
                        .when(enabled, |row| {
                            row.on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(command) = action.clone() {
                                    this.execute_command(command, window, cx);
                                }
                            }))
                        })
                        .into_any_element()
                })
            })
            .collect();
        Menu::new("settings-menu", entries)
            .debug_selector("settings-menu-panel")
            .padding(tokens::spacing::SM)
    }
}
