use super::super::*;

impl Shell {
    pub fn open_tool_picker(
        &mut self,
        panel_id: super::super::PanelId,
        anchor: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.layout.panel(&panel_id).is_none() {
            return;
        }
        self.shell.focused_panel = Some(panel_id.clone());
        self.shell.tool_picker = Some(PickerTarget::Panel(panel_id));
        self.shell.tool_picker_anchor = anchor;
        self.shell.set_tool_picker_query(String::new());
        client_ui_kit::gpui_compat::focus(window, &self.focus_handle, cx);
        cx.notify();
    }

    pub(in crate::main) fn open_empty_zone_picker(
        &mut self,
        position: ZonePosition,
        anchor: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.shell.layout.zone_open(position) || self.shell.layout.zone_has_panels(position) {
            return;
        }
        self.shell.tool_picker = Some(PickerTarget::Zone(position));
        self.shell.tool_picker_anchor = anchor;
        self.shell.set_tool_picker_query(String::new());
        client_ui_kit::gpui_compat::focus(window, &self.focus_handle, cx);
        cx.notify();
    }

    pub fn close_settings_menu(&mut self, cx: &mut Context<Self>) {
        if self.shell.settings_menu_open {
            self.shell.settings_menu_open = false;
            cx.notify();
        }
    }

    pub fn settings_menu_key_down(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.settings_menu_open && event.keystroke.key == "escape" {
            self.close_settings_menu(cx);
        }
    }

    pub fn open_settings_view(&mut self, cx: &mut Context<Self>) {
        self.open_view_in_zone(ZonePosition::Main, ViewId::new(id::VIEW_SETTINGS), cx);
        self.shell.settings_menu_open = false;
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn select_tab_in_panel(
        &mut self,
        panel_id: PanelId,
        position: ZonePosition,
        tab: PanelTab,
        cx: &mut Context<Self>,
    ) {
        self.shell.layout.set_panel_open(&panel_id, true);
        self.request_zone_open(position, true, cx);
        self.shell.open_panel_tab(&panel_id, tab);
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn close_tab_in_panel(
        &mut self,
        _panel: PanelId,
        _position: ZonePosition,
        tab: PanelTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_mutations_blocked || self.shell.layout.tab_is_pinned(&tab) {
            return;
        }
        let PanelTab::Document(document_id) = tab else {
            if self.tool_close_requires_confirmation(&tab, cx) {
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    &self.t("tab.close-resource.title"),
                    Some(&self.t("tab.close-resource.message")),
                    &[
                        gpui::PromptButton::new(self.t("tab.close-resource.confirm")),
                        gpui::PromptButton::cancel(self.t("tab.close-resource.cancel")),
                    ],
                    cx,
                );
                cx.spawn(async move |this, cx| {
                    if matches!(answer.await, Ok(0)) {
                        let _ = this.update(cx, |this, cx| {
                            if this.tab_mutations_blocked || this.shell.layout.tab_is_pinned(&tab) {
                                return;
                            }
                            if let Some(panel_id) = this.shell.layout.panel_for_tab(&tab) {
                                this.close_tool_tab(&panel_id, &tab, cx);
                                this.refresh_feature_activation(cx);
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
                return;
            }
            if let Some(panel_id) = self.shell.layout.panel_for_tab(&tab) {
                self.close_tool_tab(&panel_id, &tab, cx);
            }
            self.refresh_feature_activation(cx);
            cx.notify();
            return;
        };

        self.request_document_close(document_id, window, cx);
    }

    pub fn set_tab_mutations_blocked(&mut self, blocked: bool, cx: &mut Context<Self>) {
        self.tab_mutations_blocked = blocked;
        if blocked {
            self.tab_context = None;
        }
        cx.notify();
    }

    /// タブを1つ閉じる。閉じたタブの個体を所有する機能へ終了を伝える。
    ///
    /// Resource を持つタブは、その個体だけの Resource を終了する。他のタブの
    /// Resource には触れない。Hydration（表示の付け替え）は Layout の責務。
    pub fn close_tool_tab(&mut self, panel_id: &PanelId, tab: &PanelTab, cx: &mut Context<Self>) {
        if let Some(view) = tab.view_id() {
            self.feature_registry
                .deactivate_instance(view, &tab.instance_id(), cx);
        }
        self.shell
            .layout
            .remove_tab(panel_id, tab, client_ui_kit::time::Instant::now());
        self.schedule_empty_close(panel_id.clone(), cx);
        self.feature_registry
            .close_view_instance(&tab.instance_id());
    }

    /// タブをまとめて閉じた後に呼ぶ。`tabs` は実際に閉じたタブだけが渡される。
    ///
    /// この経路はタブの Close 操作だけが使う（Window 終了は `close_tools` を
    /// 空のまま渡す）。Resource を持つタブが消えたときだけ、個体所有者へ終了を伝える。
    pub fn close_tools_after_batch(&mut self, tabs: &[PanelTab], cx: &mut Context<Self>) {
        for tab in tabs {
            if !matches!(tab, PanelTab::Tool { .. }) || self.shell.layout.tab_is_pinned(tab) {
                continue;
            }
            let Some(panel_id) = self.shell.layout.panel_for_tab(tab) else {
                continue;
            };
            self.close_tool_tab(&panel_id, tab, cx);
        }
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn toggle_panel_controls(&mut self, cx: &mut Context<Self>) {
        self.shell.show_panel_controls = !self.shell.show_panel_controls;
        cx.notify();
    }

    pub fn close_tool_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shell.tool_picker.take().is_some() {
            self.shell.set_tool_picker_query(String::new());
            client_ui_kit::gpui_compat::focus(window, &self.focus_handle, cx);
            cx.notify();
        }
    }

    pub fn select_tool_from_picker(
        &mut self,
        target: PickerTarget,
        view: ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(position) = self.picker_position(&target) else {
            self.close_tool_picker(window, cx);
            return;
        };
        let Some(instance_policy) = self
            .feature_registry
            .tool_contributions(position)
            .into_iter()
            .find(|contribution| contribution.view.as_ref() == Some(&view))
            .map(|contribution| contribution.instance_policy)
        else {
            return;
        };
        // 宣言に従ってタブを作る。個体化する View は新しい個体、外部 Resource を
        // 参照する View は Resource 未確定の新しいタブになる。
        let tab = match instance_policy {
            protocol_types::extension_ui::ToolInstancePolicy::Shared => {
                self.shared_tab_for_view(&view)
            }
            protocol_types::extension_ui::ToolInstancePolicy::Multiple => {
                let Ok(instance) = self.shell.next_tool_instance(&view) else {
                    return;
                };
                self.new_tab_for(&view, instance, None)
            }
        };
        if !self
            .feature_registry
            .can_create_view(&view, instance_policy)
        {
            return;
        }
        let opened = match target {
            PickerTarget::Panel(panel_id) => self.shell.open_panel_tab(&panel_id, tab),
            PickerTarget::Zone(position) => self
                .shell
                .layout
                .move_tab_to_zone(position, tab, client_ui_kit::time::Instant::now())
                .map(|id| {
                    self.shell.focused_panel = Some(id);
                })
                .is_ok(),
        };
        if !opened {
            return;
        }
        self.synchronize_view_instances(cx);
        self.shell.tool_picker = None;
        self.shell.set_tool_picker_query(String::new());
        client_ui_kit::gpui_compat::focus(window, &self.focus_handle, cx);
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn tool_picker_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.tool_picker.is_none() {
            return;
        }

        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close_tool_picker(window, cx);
            return;
        }
        if key == "backspace" {
            let mut query = self.shell.tool_picker_query.clone();
            query.pop();
            self.shell.set_tool_picker_query(query);
            cx.notify();
            return;
        }
        if key == "enter" {
            if let Some(panel_id) = self.shell.tool_picker.clone()
                && let Some((view, _)) = self
                    .picker_views(&panel_id)
                    .get(self.shell.tool_picker_selected)
            {
                self.select_tool_from_picker(panel_id, view.clone(), window, cx);
            }
            return;
        }
        if matches!(key, "down" | "arrowdown" | "up" | "arrowup") {
            let count = self
                .picker_views(self.shell.tool_picker.as_ref().unwrap())
                .len();
            if count > 0 {
                self.shell.tool_picker_selected = if matches!(key, "down" | "arrowdown") {
                    (self.shell.tool_picker_selected + 1) % count
                } else {
                    self.shell
                        .tool_picker_selected
                        .checked_sub(1)
                        .unwrap_or(count - 1)
                };
                window.prevent_default();
                cx.notify();
            }
            return;
        }
        if event.keystroke.modifiers.control
            || event.keystroke.modifiers.alt
            || event.keystroke.modifiers.platform
        {
            return;
        }
        if let Some(character) = event
            .keystroke
            .key
            .chars()
            .next()
            .filter(|_| key.len() == 1)
        {
            let mut query = self.shell.tool_picker_query.clone();
            query.push(character);
            self.shell.set_tool_picker_query(query);
            window.prevent_default();
            cx.notify();
        }
    }

    pub(super) fn tool_matches(
        &self,
        contribution: &protocol_types::extension_ui::UiContribution,
    ) -> bool {
        let query = self.shell.tool_picker_query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        let title = self.contribution_title(contribution).to_lowercase();
        let view = contribution
            .view
            .as_ref()
            .map(|view| view.as_str())
            .unwrap_or_default()
            .to_lowercase();
        title.contains(&query) || view.contains(&query)
    }

    pub(super) fn picker_views(
        &self,
        target: &PickerTarget,
    ) -> Vec<(ViewId, protocol_types::extension_ui::ToolInstancePolicy)> {
        self.picker_contributions(target)
            .into_iter()
            .filter_map(|contribution| {
                Some((contribution.view.clone()?, contribution.instance_policy))
            })
            .collect()
    }

    pub(in crate::main) fn picker_contributions(
        &self,
        target: &PickerTarget,
    ) -> Vec<&protocol_types::extension_ui::UiContribution> {
        let Some(position) = self.picker_position(target) else {
            return Vec::new();
        };
        self.feature_registry
            .tool_contributions(position)
            .into_iter()
            .filter(|contribution| self.tool_matches(contribution))
            .filter(|contribution| {
                contribution.view.as_ref().is_some_and(|view| {
                    self.feature_registry
                        .can_create_view(view, contribution.instance_policy)
                })
            })
            .collect()
    }

    pub(super) fn picker_position(&self, target: &PickerTarget) -> Option<ZonePosition> {
        match target {
            PickerTarget::Panel(panel_id) => self.shell.layout.zone_for_panel(panel_id),
            PickerTarget::Zone(position) => Some(*position),
        }
    }

    pub fn schedule_empty_close(&mut self, panel_id: PanelId, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            Timer::after(crate::panel_transition::PANEL_ANIMATION_DURATION).await;
            let _ = this.update(cx, |shell, cx| {
                shell.shell.layout.finish_empty_close(&panel_id);
                shell.refresh_feature_activation(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// タブ右クリックの「分割」を、Zoneの成長端へTabを移す既存の配置操作へ接続する。
    /// 移動元にTabが残る場合だけ成立し、空Panelは作らない。
    pub(in crate::main) fn split_tab_in_panel(
        &mut self,
        panel: PanelId,
        tab: PanelTab,
        cx: &mut Context<Self>,
    ) {
        if !self.shell.layout.can_split_tab(&panel, &tab) {
            return;
        }
        let Some(position) = self.shell.layout.zone_for_panel(&panel) else {
            return;
        };
        let Some(target) = self.shell.layout.growth_panel(position) else {
            return;
        };
        let Some(edge) = self.shell.layout.split_edge(position) else {
            return;
        };
        self.drop_panel_tab(
            panel,
            tab,
            PanelDrop::Edge {
                panel: target,
                edge,
            },
            cx,
        );
    }

    pub fn drop_panel_tab(
        &mut self,
        source: PanelId,
        tab: PanelTab,
        target: PanelDrop,
        cx: &mut Context<Self>,
    ) {
        let size = self.target_zone_size(&target);
        match self.shell.layout.drop_tab(
            &source,
            &tab,
            &target,
            size,
            client_ui_kit::time::Instant::now(),
        ) {
            Ok(destination) => {
                self.shell.focused_panel = Some(destination);
                if self
                    .shell
                    .layout
                    .panel(&source)
                    .is_some_and(|panel| panel.tabs.is_empty())
                {
                    self.schedule_empty_close(source, cx);
                }
                self.refresh_feature_activation(cx);
                cx.notify();
            }
            Err(()) => {
                self.status = "この位置にはタブを配置できません".into();
                cx.notify();
            }
        }
    }
}
