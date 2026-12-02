use super::*;

use crate::HeaderMenuSection as MenuId;

impl Shell {
    pub(crate) fn toggle_header_popup(
        &mut self,
        popup: super::HeaderPopup,
        cx: &mut Context<Self>,
    ) {
        use super::HeaderPopup;
        let open = !match popup {
            HeaderPopup::Main => self.shell.header_menu_open,
            HeaderPopup::Workspace => self.shell.workspace_menu_open,
            HeaderPopup::Settings => self.shell.settings_menu_open,
        };
        self.shell.header_menu_open = open && popup == HeaderPopup::Main;
        self.shell.workspace_menu_open = open && popup == HeaderPopup::Workspace;
        self.shell.settings_menu_open = open && popup == HeaderPopup::Settings;
        self.shell.header_menu_section = None;
        if open || popup == HeaderPopup::Settings {
            self.shell.tool_picker = None;
        }
        if open && popup != HeaderPopup::Settings {
            self.shell.command_palette_open = false;
        }
        cx.notify();
    }

    pub(super) fn close_header_menu(&mut self, cx: &mut Context<Self>) {
        if self.shell.header_menu_open {
            self.shell.header_menu_open = false;
            self.shell.header_menu_section = None;
            cx.notify();
        }
    }

    pub(super) fn select_header_menu(&mut self, menu: MenuId, cx: &mut Context<Self>) {
        if self.shell.header_menu_open && self.shell.header_menu_section != Some(menu) {
            self.shell.header_menu_section = Some(menu);
            cx.notify();
        }
    }

    pub fn header_menu_key_down(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.header_menu_open && event.keystroke.key == "escape" {
            self.close_header_menu(cx);
        }
    }
}
