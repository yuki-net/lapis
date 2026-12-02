use super::*;
use types::extension_ui::{
    ChromeItemDeclaration, ChromeItemVisibility, ChromeRegion, ChromeSurface,
};
use ui_kit::components::{Popup, PopupPlacement, PopupScope, icon_button};

impl Shell {
    /// 上バーの宣言から Start / End の項目を並べる。
    pub(super) fn render_top_bar_region(
        &self,
        region: ChromeRegion,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let order = &self.shell.chrome.layout().top_items;
        let mut row = div().flex().items_center().gap(tokens::spacing::XS);
        for item in self
            .shell
            .chrome_declarations
            .items(ChromeSurface::TopBar, region, order)
        {
            if item.visibility == ChromeItemVisibility::PanelControls
                && !self.shell.show_panel_controls
            {
                continue;
            }
            row = row.child(self.render_top_bar_item(item, window, cx));
        }
        row
    }

    fn render_top_bar_item(
        &self,
        item: &ChromeItemDeclaration,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let command = item.command.clone();
        match command.as_str() {
            id::COMMAND_OPEN_HEADER_MENU => self.render_header_menu_trigger(window, cx),
            id::COMMAND_OPEN_SETTINGS_MENU => self.render_settings_menu_trigger(cx),
            id::COMMAND_TOGGLE_LEFT_ZONE
            | id::COMMAND_TOGGLE_BOTTOM_ZONE
            | id::COMMAND_TOGGLE_RIGHT_ZONE => {
                let position = zone_for_command(command.as_str()).expect("zone command");
                let zone = match position {
                    controls::ZonePosition::Left => types::extension_ui::ZonePosition::Left,
                    controls::ZonePosition::Bottom => types::extension_ui::ZonePosition::Bottom,
                    controls::ZonePosition::Right => types::extension_ui::ZonePosition::Right,
                };
                let open = self.shell.layout.zone_open(zone);
                panel_toggle_button(item.id.clone(), position, panel_state(open), cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_command(command.clone(), window, cx);
                    }))
                    .into_any_element()
            }
            _ => {
                let command_declaration = self
                    .shell
                    .chrome_declarations
                    .command(command.as_str())
                    .expect("バー項目のコマンド宣言は登録済み");
                let debug_id = match item.id.as_str() {
                    "open-search" => "header-search",
                    "open-notifications" => "header-notifications",
                    other => other,
                };
                let debug_id = debug_id.to_owned();
                icon_button(
                    ElementId::Name(item.id.clone().into()),
                    IconName::for_tool(command_declaration.icon.as_str()),
                    cx,
                )
                .debug_selector(move || debug_id.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.execute_command(command.clone(), window, cx);
                }))
                .into_any_element()
            }
        }
    }

    fn render_header_menu_trigger(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let scope = PopupScope::default();
        let menu = Popup::new(
            icon_button("header-menu", IconName::Menu, cx)
                .debug_selector(|| "header-menu-trigger".into())
                .when(self.shell.header_menu_open, |button| {
                    button.bg(theme::colors(cx).button_background_selected)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
                    this.toggle_header_popup(super::HeaderPopup::Main, cx);
                })),
            PopupPlacement::BelowStart,
            scope.clone(),
        )
        .on_dismiss(cx.listener(|this, _: &(), window, cx| {
            this.close_header_menu(cx);
            ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
        }))
        .when(self.shell.header_menu_open, |popup| {
            popup.content(self.render_header_menu(
                &scope,
                window.viewport_size().height - px(16.),
                cx,
            ))
        });
        menu.into_any_element()
    }

    fn render_settings_menu_trigger(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let scope = PopupScope::default();
        Popup::new(
            icon_button("open-settings-menu", IconName::Settings, cx)
                .debug_selector(|| "settings-menu-trigger".into())
                .when(self.shell.settings_menu_open, |button| {
                    button.bg(theme::colors(cx).button_background_selected)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
                    this.toggle_header_popup(super::HeaderPopup::Settings, cx);
                })),
            PopupPlacement::BelowStart,
            scope,
        )
        .on_dismiss(cx.listener(|this, _: &(), window, cx| {
            this.close_settings_menu(cx);
            ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
        }))
        .when(self.shell.settings_menu_open, |popup| {
            popup.content(self.render_settings_menu(cx))
        })
        .into_any_element()
    }
}

fn zone_for_command(command: &str) -> Option<controls::ZonePosition> {
    match command {
        id::COMMAND_TOGGLE_LEFT_ZONE => Some(controls::ZonePosition::Left),
        id::COMMAND_TOGGLE_BOTTOM_ZONE => Some(controls::ZonePosition::Bottom),
        id::COMMAND_TOGGLE_RIGHT_ZONE => Some(controls::ZonePosition::Right),
        _ => None,
    }
}

fn panel_state(open: bool) -> controls::PanelState {
    if open {
        controls::PanelState::Open
    } else {
        controls::PanelState::Close
    }
}

fn panel_toggle_button(
    id: String,
    position: controls::ZonePosition,
    state: controls::PanelState,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    ui_kit::components::header_button(
        ElementId::Name(id.into()),
        controls::PanelToggleIcon::new(position, state),
        cx,
    )
    .w(tokens::size::HEADER_BUTTON)
}
