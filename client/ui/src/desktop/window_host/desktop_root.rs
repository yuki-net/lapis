use super::*;

impl DesktopRoot {
    /// Refreshes the root's local view and panel placement from the group and schedules persistence.
    pub(crate) fn synchronize_group(&mut self, cx: &mut Context<Self>) {
        self.group.update(cx, |group, cx| {
            group.configure_editor(ROOT_HOST, &self.editor, cx)
        });
        let status = self.group.read(cx).status.clone();
        if !status.is_empty() {
            self.shell
                .update(cx, |shell, cx| shell.set_status(status, cx));
        }
        if let Some(snapshot) = self.group.read(cx).latest.clone() {
            let mut snapshot = snapshot;
            snapshot.active = self.editor.read(cx).document_id();
            let local = self.editor.read(cx).local_snapshot(&snapshot);
            self.apply_snapshot(&local, cx);
            self.record_window_layout(cx);
            apply_panel_layout(&self.group, ROOT_HOST, &self.shell, cx);
            self.schedule_persist(cx);
            // タブの開閉とアクティブ文書を共有へ送る。パネル寸法は送らない。
            self.schedule_session_view_publish(cx);
        }
    }

    /// Records root panel placements and removes absent root tools while preserving detached ownership.
    pub(crate) fn record_window_layout(&mut self, cx: &mut Context<Self>) {
        let placements = self.shell.read(cx).shell.layout.placements();
        self.group.update(cx, |group, _| {
            group.layout.tabs.retain(|tab, (owner, _)| {
                *owner != ROOT_HOST
                    || !matches!(tab, PanelTab::Tool { .. })
                    || placements.iter().any(|(present, _)| present == tab)
            });
            for (tab, target_panel) in placements {
                if let PanelTab::Document(id) = &tab
                    && group
                        .latest
                        .as_ref()
                        .is_some_and(|snapshot| !snapshot.tabs.iter().any(|tab| &tab.id == id))
                {
                    continue;
                }
                let (owner, position) = group
                    .layout
                    .tabs
                    .entry(tab)
                    .or_insert((ROOT_HOST, TabDestination::Panel(target_panel.clone())));
                if *owner == ROOT_HOST {
                    *position = TabDestination::Panel(target_panel);
                }
            }
        });
    }

    /// Dispatches a host's tab, document, save, or close command through this group's root.
    /// Ignores commands while closing and command variants unsupported by detached hosts.
    pub(crate) fn host_command(
        &mut self,
        host: HostId,
        command: UiCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.group.read(cx).closing {
            return;
        }
        if self.group.read(cx).synchronization_required
            && !matches!(
                command,
                UiCommand::CloseWindow | UiCommand::CloseDocument(_)
            )
        {
            self.set_status(
                "状態を再確認するため、もう一度CloseまたはQuitを実行してください".into(),
                cx,
            );
            return;
        }
        match command {
            UiCommand::ReleaseTab(drag, point) => self.release_tab(host, drag, point, window, cx),
            UiCommand::MoveTab(drag, panel_id) => {
                if drag.group == Some(self.group.entity_id()) {
                    self.transfer_tab_to_panel(drag.source_host, host, panel_id, drag.tab, cx);
                }
            }
            UiCommand::CloseWindow => self.close_hosts(host, None, window, cx),
            UiCommand::CloseDocument(id) => self.close_hosts(host, Some(id), window, cx),
            UiCommand::CloseTabs(tabs) => self.close_tabs(host, tabs, window, cx),
            UiCommand::ActivateDocument(id) => {
                if self.group.read(cx).documents(host).contains(&id) {
                    let editor = self.group.read(cx).members[&host].editor.clone();
                    editor.update(cx, |editor, cx| editor.activate(id, cx));
                    crate::gpui_compat::focus(window, &editor.focus_handle(cx), cx);
                }
            }
            UiCommand::Save => {
                let editor = self.group.read(cx).members[&host].editor.clone();
                editor.update(cx, |editor, cx| {
                    editor.submit(
                        false,
                        |client| {
                            client
                                .editor
                                .save_document()
                                .map(|_| ())
                                .map_err(|e| e.to_string())
                        },
                        cx,
                    );
                });
            }
            _ => {}
        }
    }

    /// Moves an eligible document tab to an existing group member, seeding its selection and scroll state.
    /// Selects the destination document and panel; invalid ownership, pending input, or closing blocks the move.
    pub(super) fn transfer_tab(
        &mut self,
        source: HostId,
        target: HostId,
        panel: ZonePosition,
        tab: PanelTab,
        cx: &mut Context<Self>,
    ) {
        self.transfer_tab_to_destination(source, target, TabDestination::Zone(panel), tab, cx);
    }

    pub(super) fn transfer_tab_to_panel(
        &mut self,
        source: HostId,
        target: HostId,
        target_panel: crate::shell::PanelId,
        tab: PanelTab,
        cx: &mut Context<Self>,
    ) {
        self.transfer_tab_to_destination(
            source,
            target,
            TabDestination::Panel(target_panel),
            tab,
            cx,
        );
    }

    pub(super) fn transfer_tab_to_destination(
        &mut self,
        source: HostId,
        target: HostId,
        destination: TabDestination,
        tab: PanelTab,
        cx: &mut Context<Self>,
    ) {
        if self.group.read(cx).closing
            || !self.can_move_tab(source, &tab, cx)
            || !self.group.read(cx).members.contains_key(&target)
        {
            return;
        }
        if let TabDestination::Panel(target_panel) = &destination
            && self.group.read(cx).members[&target]
                .shell
                .read(cx)
                .shell
                .layout
                .panel(target_panel)
                .is_none()
        {
            return;
        }
        let was_pinned = self
            .group
            .read(cx)
            .members
            .get(&source)
            .is_some_and(|member| member.shell.read(cx).shell.layout.tab_is_pinned(&tab));
        let view = match &tab {
            PanelTab::Document(id) => self
                .group
                .read(cx)
                .members
                .get(&source)
                .and_then(|member| member.editor.read(cx).tab_view(id)),
            _ => None,
        };
        if let Some(view) = view
            && let Some(member) = self.group.read(cx).members.get(&target)
        {
            let editor = member.editor.clone();
            editor.update(cx, |editor, _| editor.seed_view(view));
        }
        let focus_panel = match &destination {
            TabDestination::Panel(panel_id) => Some(panel_id.clone()),
            TabDestination::Zone(_) => None,
        };
        self.group.update(cx, |group, cx| {
            if group.layout.move_tab_to(source, target, destination, &tab) {
                if was_pinned {
                    group.layout.pending_pins.insert(tab.clone(), target);
                }
                group.members[&target].shell.update(cx, |shell, cx| {
                    shell.shell.focused_panel = focus_panel;
                    cx.notify();
                });
                let editor = group.members[&target].editor.clone();
                group.configure_editor(target, &editor, cx);
                if let (Some(snapshot), PanelTab::Document(id)) = (&group.latest, &tab) {
                    editor.update(cx, |editor, cx| {
                        editor.select_transferred(snapshot, id.clone(), cx)
                    });
                }
                cx.notify();
            }
        });
        // open_window 中に登録した購読は effect の最後に有効になる。
        // 初回 snapshot と同じ通知に併合されても新しい Host に配置を渡す。
        let group = self.group.clone();
        cx.defer(move |cx| group.update(cx, |_, cx| cx.notify()));
    }

    /// Opens a detached window at the default bounds for an eligible document tab.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn detach_tab(&mut self, host: HostId, tab: PanelTab, cx: &mut Context<Self>) {
        self.detach_tab_at(host, tab, None, cx);
    }

    /// Opens a detached window before transferring an eligible document tab into it.
    /// An optional physical screen point positions it on Windows. Opening failures
    /// retain the source placement and become status messages.
    pub(super) fn detach_tab_at(
        &mut self,
        host: HostId,
        tab: PanelTab,
        point: Option<drag::ScreenPoint>,
        cx: &mut Context<Self>,
    ) {
        if !self.can_move_tab(host, &tab, cx) {
            return;
        }
        let id = self.group.update(cx, |group, _| group.layout.add_window());
        let group = self.group.clone();
        let root = cx.entity().downgrade();
        let worker = self.worker.clone();
        let options = crate::desktop::window_options(cx);
        let result = cx.open_window(options, move |window, cx| {
            cx.new(|cx| WindowHost::new(group, id, root, worker, window, cx))
        });
        match result {
            Ok(handle) => {
                if let Some(point) = point {
                    let _ = handle.update(cx, |_, window, _| drag::position_window(window, point));
                }
                self.transfer_tab(host, id, ZonePosition::Main, tab, cx);
            }
            Err(error) => {
                self.group
                    .update(cx, |group, _| group.layout.remove_window(id));
                self.set_status(format!("Windowを開けませんでした: {error}"), cx);
            }
        }
    }
}

/// Waits asynchronously for one worker response, returning its result or an error if the channel disconnects.
pub(crate) async fn wait_client<T>(
    receiver: std::sync::mpsc::Receiver<Result<T, String>>,
) -> Result<T, String> {
    loop {
        match receiver.try_recv() {
            Ok(result) => return result,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Err("Client workerが終了しました".into());
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                crate::timer::Timer::after(std::time::Duration::from_millis(16)).await;
            }
        }
    }
}
