use super::*;
use crate::chrome::declaration::{self, TabContextAction, TabContextEnabled, TabContextVisibility};
use ui_kit::components::{Menu, MenuEntry, MenuItemSpec};

impl Shell {
    pub(super) fn render_tab_context(
        &self,
        (panel_id, tab, anchor): (PanelId, PanelTab, Point<Pixels>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pinned = self.shell.layout.tab_is_pinned(&tab);
        // 分割の追加位置はZoneの成長端に固定されているため、絶対方向ではなく軸で示す。
        let split_edge = self
            .shell
            .layout
            .zone_for_panel(&panel_id)
            .and_then(|position| self.shell.layout.split_edge(position));
        let can_split = self.shell.layout.can_split_tab(&panel_id, &tab);
        let split_horizontal = can_split && split_edge != Some(PanelEdge::Top);
        let split_vertical = can_split && split_edge == Some(PanelEdge::Top);
        let items = declaration::TAB_CONTEXT_ITEMS
            .iter()
            .filter(|item| match item.visible {
                TabContextVisibility::Always => true,
                TabContextVisibility::WhenPinned => pinned,
                TabContextVisibility::WhenUnpinned => !pinned,
            })
            .collect::<Vec<_>>();
        let entries = items
            .into_iter()
            .map(|item| {
                let key = item.id;
                let enabled = item.action.is_some()
                    && match (item.action, item.enabled) {
                        (Some(TabContextAction::SplitHorizontal), _) => split_horizontal,
                        (Some(TabContextAction::SplitVertical), _) => split_vertical,
                        (_, TabContextEnabled::Always) => true,
                        (_, TabContextEnabled::WhenUnpinned) => !pinned,
                    };
                let action = item.action;
                let spec = MenuItemSpec {
                    id: key.into(),
                    label: self.t(item.label).into(),
                    shortcut: None,
                    icon: None,
                    enabled,
                    selected: false,
                    indent: 0,
                    tree: None,
                    submenu: false,
                    separator_before: item.separator_before,
                };
                let panel_id = panel_id.clone();
                let tab = tab.clone();
                MenuEntry::new(spec, cx, |row| {
                    row.debug_selector(move || key.into())
                        .when_some(action.filter(|_| enabled), |row, action| {
                            row.on_click(cx.listener(move |this, _, _, cx| {
                                this.tab_context = None;
                                if this.tab_mutations_blocked {
                                    return;
                                }
                                match action {
                                    TabContextAction::Pin => {
                                        this.shell.layout.set_tab_pinned(&tab, !pinned);
                                    }
                                    TabContextAction::SplitHorizontal
                                    | TabContextAction::SplitVertical => {
                                        this.split_tab_in_panel(panel_id.clone(), tab.clone(), cx);
                                    }
                                    TabContextAction::Customize => {
                                        let surface = this
                                            .shell
                                            .layout
                                            .zone_for_panel(&panel_id)
                                            .map(|position| match position {
                                                ZonePosition::Left => {
                                                    types::extension_ui::ChromeSurface::LeftBar
                                                }
                                                ZonePosition::Right => {
                                                    types::extension_ui::ChromeSurface::RightBar
                                                }
                                                ZonePosition::Bottom => {
                                                    types::extension_ui::ChromeSurface::BottomBar
                                                }
                                                ZonePosition::Main => {
                                                    types::extension_ui::ChromeSurface::TopBar
                                                }
                                            })
                                            .unwrap_or(types::extension_ui::ChromeSurface::TopBar);
                                        this.open_chrome_customizer(surface, cx);
                                    }
                                    TabContextAction::CustomShortcut => {
                                        let surface = this
                                            .shell
                                            .layout
                                            .zone_for_panel(&panel_id)
                                            .map(|position| match position {
                                                ZonePosition::Left => {
                                                    types::extension_ui::ChromeSurface::LeftBar
                                                }
                                                ZonePosition::Right => {
                                                    types::extension_ui::ChromeSurface::RightBar
                                                }
                                                ZonePosition::Bottom => {
                                                    types::extension_ui::ChromeSurface::BottomBar
                                                }
                                                ZonePosition::Main => {
                                                    types::extension_ui::ChromeSurface::TopBar
                                                }
                                            })
                                            .unwrap_or(types::extension_ui::ChromeSurface::TopBar);
                                        this.open_custom_shortcut_picker(surface, cx);
                                    }
                                    _ => {
                                        let tabs = this
                                            .shell
                                            .layout
                                            .panel(&panel_id)
                                            .map(|panel| {
                                                panel
                                                    .tabs
                                                    .iter()
                                                    .filter(|candidate| {
                                                        this.shell.view_visible(candidate)
                                                            && !panel.pinned.contains(*candidate)
                                                            && match action {
                                                                TabContextAction::Close => {
                                                                    *candidate == &tab
                                                                }
                                                                TabContextAction::CloseOthers => {
                                                                    *candidate != &tab
                                                                }
                                                                TabContextAction::CloseAll => true,
                                                                TabContextAction::SplitHorizontal
                                                                | TabContextAction::SplitVertical
                                                                | TabContextAction::Pin
                                                                | TabContextAction::Customize
                                                                | TabContextAction::CustomShortcut => {
                                                                    false
                                                                }
                                                            }
                                                    })
                                                    .cloned()
                                                    .collect::<Vec<_>>()
                                            })
                                            .unwrap_or_default();
                                        if !tabs.is_empty() {
                                            cx.emit(UiCommand::CloseTabs(tabs));
                                        }
                                    }
                                }
                                cx.notify();
                            }))
                        })
                        .into_any_element()
                })
            })
            .collect();
        ui_kit::components::floating_tree(anchor, point(px(0.), px(0.))).child(
            div()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tab_context = None;
                    cx.notify();
                }))
                .child(Menu::new("tab-context-menu", entries).debug_selector("tab-context-menu")),
        )
    }
}

#[cfg(test)]
mod tests;
