use super::*;
use ui_kit::components::{Menu, MenuEntry, MenuItemSpec};

#[derive(Clone, Copy)]
enum TabAction {
    Close,
    CloseOthers,
    CloseAll,
    SplitHorizontal,
    SplitVertical,
    Pin,
}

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
        let items = [
            ("tab.context.close", Some(TabAction::Close), !pinned, false),
            (
                "tab.context.close-others",
                Some(TabAction::CloseOthers),
                true,
                false,
            ),
            (
                "tab.context.close-all",
                Some(TabAction::CloseAll),
                true,
                false,
            ),
            (
                "tab.context.split-horizontal",
                Some(TabAction::SplitHorizontal),
                split_horizontal,
                true,
            ),
            (
                "tab.context.split-vertical",
                Some(TabAction::SplitVertical),
                split_vertical,
                false,
            ),
            (
                if pinned {
                    "tab.context.unpin"
                } else {
                    "tab.context.pin"
                },
                Some(TabAction::Pin),
                true,
                true,
            ),
        ];
        let entries = items
            .into_iter()
            .map(|(key, action, enabled, separator)| {
                let spec = MenuItemSpec {
                    id: key.into(),
                    label: self.t(key).into(),
                    shortcut: None,
                    icon: None,
                    enabled,
                    selected: false,
                    indent: 0,
                    tree: None,
                    submenu: false,
                    separator_before: separator,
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
                                    TabAction::Pin => {
                                        this.shell.layout.set_tab_pinned(&tab, !pinned);
                                    }
                                    TabAction::SplitHorizontal | TabAction::SplitVertical => {
                                        this.split_tab_in_panel(panel_id.clone(), tab.clone(), cx);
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
                                                                TabAction::Close => {
                                                                    *candidate == &tab
                                                                }
                                                                TabAction::CloseOthers => {
                                                                    *candidate != &tab
                                                                }
                                                                TabAction::CloseAll => true,
                                                                TabAction::SplitHorizontal
                                                                | TabAction::SplitVertical
                                                                | TabAction::Pin => false,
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
