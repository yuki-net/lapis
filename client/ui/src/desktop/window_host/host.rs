use super::*;

/// 各 Window が Shell・Editor の focus/scroll/active tab と購読だけを所有する。
pub(super) struct WindowHost {
    root: WeakEntity<DesktopRoot>,
    group: Entity<WindowGroup>,
    host: HostId,
    shell: Entity<Shell>,
    editor: Entity<Editor>,
    _subscriptions: Vec<Subscription>,
}

impl WindowHost {
    /// Registers a detached window with local editor and shell state over the group's existing worker.
    /// Subscribes to group updates and routes commands and close requests through the root without polling.
    pub(super) fn new(
        group: Entity<WindowGroup>,
        host: HostId,
        root: WeakEntity<DesktopRoot>,
        worker: crate::client_adapter::ClientWorker<crate::client_adapter::DocumentClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = cx.new(|cx| Editor::new_with_initial_snapshot(worker, false, cx));
        let shell = cx.new(|cx| {
            Shell::new(
                editor.clone().into(),
                HashMap::new(),
                crate::features::bundled_registry(),
                cx,
            )
        });
        // 新しい Window は稼働中拡張の宣言を現在のスナップショットから引き継ぐ。
        // 拡張状態が変わらない限り再同期されないため、builtin だけから始めない。
        let chrome = group
            .read(cx)
            .members
            .values()
            .next()
            .map(|member| member.shell.read(cx).shell.chrome_declarations.clone());
        shell.update(cx, |shell, _| {
            shell.host = host;
            shell.group = Some(group.entity_id());
            shell.detached = true;
            if let Some(chrome) = chrome {
                shell.shell.chrome_declarations = chrome;
            }
        });
        group.update(cx, |group, _| {
            group.members.insert(
                host,
                HostMember {
                    handle: window.window_handle(),
                    editor: editor.clone(),
                    shell: shell.clone(),
                    bounds: window.window_bounds(),
                },
            );
        });
        let command_root = root.clone();
        let editor_group = group.clone();
        let mut subscriptions = vec![
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.shell
                        .update(cx, |shell, cx| shell.cancel_tab_drag(window, cx));
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                this.group.update(cx, |group, _| {
                    if let Some(member) = group.members.get_mut(&this.host) {
                        member.bounds = window.window_bounds();
                    }
                });
            }),
            cx.subscribe_in(&shell, window, move |_, _, command, window, cx| {
                let _ = command_root.update(cx, |root, cx| {
                    root.host_command(host, command.clone(), window, cx)
                });
            }),
            cx.subscribe(&editor, move |this, _, event, cx| match event {
                EditorEvent::Snapshot(snapshot) => {
                    editor_group.update(cx, |group, cx| group.publish(*snapshot.clone(), cx));
                    this.synchronize(cx);
                }
                EditorEvent::Idle => this.synchronize(cx),
                EditorEvent::Status(message) => this
                    .shell
                    .update(cx, |shell, cx| shell.set_status(message.clone(), cx)),
                _ => {}
            }),
            cx.observe(&group, |this, _, cx| this.synchronize(cx)),
            cx.observe(&editor, |this, _, cx| this.update_presentation(cx)),
        ];
        // native close と独自 Window Controls を同じ終了経路へ集約する。
        let close_root = root.clone();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = close_root.update(cx, |root, cx| {
                root.host_command(host, UiCommand::CloseWindow, window, cx)
            });
            false
        });
        let release_group = group.clone();
        subscriptions.push(cx.on_release(move |_, cx| {
            release_group.update(cx, |group, cx| {
                group.members.remove(&host);
                group.layout.remove_window(host);
                cx.notify();
            });
        }));
        crate::gpui_compat::focus(window, &editor.focus_handle(cx), cx);
        let mut this = Self {
            root,
            group,
            host,
            shell,
            editor,
            _subscriptions: subscriptions,
        };
        this.synchronize(cx);
        this
    }

    /// Refreshes this host's document filter, locale, nonempty group status, and shell presentation.
    fn synchronize(&mut self, cx: &mut Context<Self>) {
        self.group.update(cx, |group, cx| {
            group.configure_editor(self.host, &self.editor, cx)
        });
        let locale = self.group.read(cx).locale.clone();
        let status = self.group.read(cx).status.clone();
        self.shell.update(cx, |shell, cx| {
            shell.set_locale(locale, cx);
            if !status.is_empty() {
                shell.set_status(status, cx);
            }
        });
        self.update_presentation(cx);
    }

    /// Updates the detached shell from the latest snapshot and local editor state, then applies panel placement.
    /// Does nothing until a group snapshot is available.
    fn update_presentation(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.group.read(cx).latest.as_ref() else {
            return;
        };
        let editor = self.editor.read(cx);
        let mut snapshot = snapshot.clone();
        snapshot.active = editor.document_id();
        let snapshot = editor.local_snapshot(&snapshot);
        let presentation = ShellPresentation {
            documents: snapshot.tabs,
            active: editor.document_id(),
            root: snapshot.root,
            workspace_name: snapshot.workspace_name,
            cursor: editor.cursor_line_column(),
            line_ending: if editor.document().contains_crlf() {
                "CRLF"
            } else {
                "LF"
            },
            encoding: editor.document().encoding(),
            ..Default::default()
        };
        self.shell
            .update(cx, |shell, cx| shell.update_presentation(presentation, cx));
        apply_panel_layout(&self.group, self.host, &self.shell, cx);
    }
}

impl Render for WindowHost {
    /// Renders the detached shell and routes Quit through the root's application close flow.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        gpui::div()
            .size_full()
            .on_action(cx.listener(|this, _: &crate::app::Quit, window, cx| {
                cx.stop_propagation();
                let _ = this
                    .root
                    .update(cx, |root, cx| root.close_application(window, cx));
            }))
            .child(self.shell.clone())
    }
}
