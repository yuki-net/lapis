use super::*;
use crate::chrome::declaration;
use crate::chrome::state::ChromeSlot;
use client_ui_kit::components::{Popup, PopupPlacement, PopupScope, icon_button};
use protocol_types::extension_ui::{ChromeItemVisibility, ChromeRegion, ChromeSlotSource};

impl Shell {
    /// 上バーの利用者配置から Start / Center / End の項目を並べる。
    pub(super) fn render_top_bar_region(
        &self,
        region: ChromeRegion,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut row = div().flex().items_center().gap(tokens::spacing::XS);
        for slot in self
            .shell
            .chrome
            .slots(protocol_types::extension_ui::ChromeSurface::TopBar, region)
        {
            if slot.visibility == ChromeItemVisibility::PanelControls
                && !self.shell.show_panel_controls
            {
                continue;
            }
            let content = self.render_top_bar_slot(&slot, window, cx);
            row = row.child(self.chrome_slot_wrapper(content, &slot, cx));
        }
        // 拡張が宣言した項目は ChromeRegistry から読む。コア項目は ChromeState が所有する。
        for item in self
            .shell
            .chrome_declarations
            .extension_items(protocol_types::extension_ui::ChromeSurface::TopBar, region)
        {
            if item.visibility == ChromeItemVisibility::PanelControls
                && !self.shell.show_panel_controls
            {
                continue;
            }
            let slot = ChromeSlot {
                id: item.id.clone(),
                source: item.source.clone(),
                surface: item.surface,
                region: item.region,
                order: item.order,
                hidden: false,
                visibility: item.visibility,
            };
            let content = self.render_top_bar_slot(&slot, window, cx);
            // 拡張項目は ChromeState の利用者配置を持たないため、表示だけ行う。
            row = row.child(content);
        }
        if self.customize_open {
            row = row.child(self.render_chrome_drop_zone(
                protocol_types::extension_ui::ChromeSurface::TopBar,
                region,
                None,
                cx,
            ));
        }
        row
    }

    fn render_top_bar_slot(
        &self,
        slot: &ChromeSlot,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        match &slot.source {
            ChromeSlotSource::Command(command) => match command.as_str() {
                id::COMMAND_OPEN_HEADER_MENU => self.render_header_menu_trigger(window, cx),
                id::COMMAND_OPEN_SETTINGS_MENU => self.render_settings_menu_trigger(cx),
                id::COMMAND_TOGGLE_LEFT_ZONE
                | id::COMMAND_TOGGLE_BOTTOM_ZONE
                | id::COMMAND_TOGGLE_RIGHT_ZONE => {
                    let position = zone_for_command(command.as_str()).expect("zone command");
                    let zone = match position {
                        controls::ZonePosition::Left => {
                            protocol_types::extension_ui::ZonePosition::Left
                        }
                        controls::ZonePosition::Bottom => {
                            protocol_types::extension_ui::ZonePosition::Bottom
                        }
                        controls::ZonePosition::Right => {
                            protocol_types::extension_ui::ZonePosition::Right
                        }
                    };
                    let open = self.shell.layout.zone_open(zone);
                    let command = command.clone();
                    panel_toggle_button(
                        ElementId::Name(slot.id.clone().into()),
                        position,
                        panel_state(open),
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_command(command.clone(), window, cx);
                    }))
                    .into_any_element()
                }
                _ => {
                    let command_declaration = declaration::find_command(command.as_str())
                        .expect("バー項目のコマンド宣言は登録済み");
                    let debug_id = if slot.id == "chrome.open-search" {
                        "header-search".to_owned()
                    } else if slot.id == "chrome.open-notifications" {
                        "header-notifications".to_owned()
                    } else {
                        slot.id.clone()
                    };
                    let command = command.clone();
                    icon_button(
                        ElementId::Name(slot.id.clone().into()),
                        IconName::for_tool(command_declaration.icon),
                        cx,
                    )
                    .debug_selector(move || debug_id.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_command(command.clone(), window, cx);
                    }))
                    .into_any_element()
                }
            },
            ChromeSlotSource::Widget(widget) => self.render_chrome_widget(*widget, cx),
            ChromeSlotSource::Custom(_) => self.render_chrome_slot(slot, cx),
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
                    client_ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
                    this.toggle_header_popup(super::HeaderPopup::Main, cx);
                })),
            PopupPlacement::BelowStart,
            scope.clone(),
        )
        .on_dismiss(cx.listener(|this, _: &(), window, cx| {
            this.close_header_menu(cx);
            client_ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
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
                    client_ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
                    this.toggle_header_popup(super::HeaderPopup::Settings, cx);
                })),
            PopupPlacement::BelowStart,
            scope,
        )
        .on_dismiss(cx.listener(|this, _: &(), window, cx| {
            this.close_settings_menu(cx);
            client_ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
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
    id: ElementId,
    position: controls::ZonePosition,
    state: controls::PanelState,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
    client_ui_kit::components::header_button(
        id,
        controls::PanelToggleIcon::new(position, state),
        cx,
    )
    .w(tokens::size::HEADER_BUTTON)
}
