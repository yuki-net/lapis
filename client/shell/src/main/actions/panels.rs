use super::super::*;

impl Shell {
    pub(in crate::main) fn panel_visibility_entries(
        &self,
    ) -> Vec<(super::super::PanelId, String, bool)> {
        self.shell
            .layout
            .panel_ids()
            .into_iter()
            .filter_map(|id| {
                let panel = self.shell.layout.panel(&id)?;
                let position = self.shell.layout.zone_for_panel(&id)?;
                let zone = match position {
                    ZonePosition::Left => self.t("panel.left"),
                    ZonePosition::Bottom => self.t("panel.bottom"),
                    ZonePosition::Right => self.t("panel.right"),
                    ZonePosition::Main => return None,
                };
                let title = panel
                    .active
                    .as_ref()
                    .or_else(|| panel.tabs.first())
                    .map(|tab| self.tab_title(position, tab))
                    .unwrap_or_else(|| self.t("panel.empty"));
                let open = panel.requested_open();
                let action = self.t(if open { "panel.hide" } else { "panel.show" });
                Some((id, format!("{action} {zone} · {title}"), open))
            })
            .collect()
    }
    pub fn toggle_preview(&mut self, _: &TogglePreview, _: &mut Window, cx: &mut Context<Self>) {
        self.open_view_in_zone(ZonePosition::Right, ViewId::new(id::VIEW_PREVIEW), cx);
        self.shell.command_palette_open = false;
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn toggle_bottom_zone(
        &mut self,
        _: &ToggleBottomZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.execute_command(id::COMMAND_TOGGLE_BOTTOM_ZONE.into(), window, cx);
    }

    pub fn toggle_left_zone(
        &mut self,
        _: &ToggleLeftZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.execute_command(id::COMMAND_TOGGLE_LEFT_ZONE.into(), window, cx);
    }

    pub fn toggle_right_zone(
        &mut self,
        _: &ToggleRightZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.execute_command(id::COMMAND_TOGGLE_RIGHT_ZONE.into(), window, cx);
    }

    pub fn toggle_zone(&mut self, position: ZonePosition, cx: &mut Context<Self>) {
        if position == ZonePosition::Main {
            return;
        }
        let open = !self.shell.layout.zone_open(position);
        self.shell.layout.set_zone_open(position, open);
        if !open
            && self
                .shell
                .focused_panel
                .as_ref()
                .and_then(|panel| self.shell.layout.zone_for_panel(panel))
                .is_some_and(|zone| zone == position)
        {
            self.shell.focused_panel = None;
        }
        cx.notify();
    }

    pub(in crate::main) fn toggle_panel_visibility(
        &mut self,
        panel_id: super::super::PanelId,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.shell.layout.panel(&panel_id) else {
            return;
        };
        let open = !panel.requested_open();
        self.shell.layout.set_panel_open(&panel_id, open);
        if !open && self.shell.focused_panel.as_ref() == Some(&panel_id) {
            self.shell.focused_panel = None;
        }
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub(in crate::main) fn execute_toggle_zone(
        &mut self,
        position: ZonePosition,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_zone(position, cx);
        client_ui_kit::gpui_compat::focus(window, &self.focus_handle, cx);
        self.shell.command_palette_open = false;
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn open_view_in_zone(
        &mut self,
        position: ZonePosition,
        view: ViewId,
        cx: &mut Context<Self>,
    ) {
        // 個体化する View はタブごとに独立した実体を持つ。依頼された View が
        // その宣言なら、共有タブではなく新しい個体を1つ開く。実体を作れない
        // Shell（Window 外など）ではタブだけ増やさない。
        let tab = if self.tab_is_multiple(&view) {
            if !self.feature_registry.can_create_view(
                &view,
                protocol_types::extension_ui::ToolInstancePolicy::Multiple,
            ) {
                return;
            }
            match self.shell.next_tool_instance(&view) {
                Ok(instance) => self.new_tab_for(&view, instance, None),
                Err(_) => return,
            }
        } else {
            PanelTab::tool(view)
        };
        let _ =
            self.shell
                .layout
                .move_tab_to_zone(position, tab, client_ui_kit::time::Instant::now());
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub(super) fn tab_is_multiple(&self, view: &ViewId) -> bool {
        self.feature_registry
            .declaration(view)
            .is_some_and(|declaration| {
                declaration.instance_policy
                    == protocol_types::extension_ui::ToolInstancePolicy::Multiple
            })
    }

    /// 参照先 Resource のタブを開く。
    ///
    /// 既に同じ Resource を参照するタブがあればそのタブを選ぶ。無ければ新しい
    /// タブを1つ作り、その Resource へ接続する。Resource の意味は宣言側が決める。
    pub fn open_resource_tab(&mut self, view: ViewId, resource: String, cx: &mut Context<Self>) {
        if let Some((tab, panel_id)) = self
            .shell
            .layout
            .placements()
            .into_iter()
            .find(|(tab, _)| tab.resource() == Some(resource.as_str()))
        {
            self.focus_tab(&panel_id, &tab);
            self.refresh_feature_activation(cx);
            cx.notify();
            return;
        }
        let Ok(instance) = self.shell.next_tool_instance(&view) else {
            return;
        };
        let tab = self.new_tab_for(&view, instance, Some(resource));
        if let Ok(panel_id) = self.shell.layout.move_tab_to_zone(
            ZonePosition::Bottom,
            tab.clone(),
            client_ui_kit::time::Instant::now(),
        ) {
            self.focus_tab(&panel_id, &tab);
        }
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub(super) fn focus_tab(&mut self, panel_id: &PanelId, tab: &PanelTab) {
        self.shell.layout.set_panel_open(panel_id, true);
        if let Some(position) = self.shell.layout.zone_for_panel(panel_id) {
            self.shell.layout.set_zone_open(position, true);
        }
        self.shell.layout.activate_existing_tab(tab);
        self.shell.focused_panel = Some(panel_id.clone());
    }

    pub fn close_zone(&mut self, position: ZonePosition, cx: &mut Context<Self>) {
        if position == ZonePosition::Main {
            return;
        }
        self.request_zone_open(position, false, cx);
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    pub fn focus_view_in_zone(
        &mut self,
        position: ZonePosition,
        view: ViewId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_view_in_zone(position, view.clone(), cx);
        self.shell.focused_panel = self.shell.layout.find_tab(&PanelTab::tool(view));
        client_ui_kit::gpui_compat::focus(window, &self.focus_handle, cx);
    }

    pub fn request_zone_open_with_duration(
        &mut self,
        position: ZonePosition,
        open: bool,
        _duration: Duration,
        cx: &mut Context<Self>,
    ) {
        self.shell.layout.set_zone_open(position, open);
        cx.notify();
    }

    pub(super) fn request_zone_open(
        &mut self,
        position: ZonePosition,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        self.request_zone_open_with_duration(
            position,
            open,
            crate::panel_transition::PANEL_ANIMATION_DURATION,
            cx,
        );
    }
}
