use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn root_subscriptions(
    group: &Entity<crate::window_host::WindowGroup>,
    settings: &Entity<SettingsFeature>,
    shell: &Entity<Shell>,
    files: &Entity<FilesFeature>,
    search: &Entity<SearchFeature>,
    conversation: &Entity<ConversationFeature>,
    editor: &Entity<Editor>,
    window: &mut Window,
    cx: &mut Context<DesktopRoot>,
) -> Vec<Subscription> {
    vec![
        cx.observe_window_activation(window, |root, window, cx| {
            if !window.is_window_active() {
                root.shell
                    .update(cx, |shell, cx| shell.cancel_tab_drag(window, cx));
                return;
            }
            // スリープやバックグラウンドから戻ったら snapshot を取り直して再同期する。
            root.resync_remote_session_view(cx);
            root.sync_session_view_stale(cx);
        }),
        cx.observe_window_bounds(window, |root, window, cx| {
            root.group.update(cx, |group, _| {
                if let Some(member) = group.members.get_mut(&0) {
                    member.bounds = window.window_bounds();
                }
            });
        }),
        cx.observe(group, |root, _, cx| root.synchronize_group(cx)),
        cx.subscribe(
            settings,
            |root, _, values: &client_state::ResolvedSettings, cx| {
                let locale = values.locale();
                root.shell
                    .update(cx, |shell, cx| shell.set_locale(locale.clone(), cx));
                if let Some(update) = root.update.clone() {
                    update.update(cx, |update, cx| {
                        update.set_locale(locale.clone(), cx);
                        update.settings_changed(cx);
                    });
                }
                root.group.update(cx, |group, cx| {
                    group.locale = locale;
                    cx.notify();
                });
                cx.refresh_windows();
            },
        ),
        cx.subscribe_in(shell, window, |root, _, command, window, cx| {
            root.command(command.clone(), window, cx)
        }),
        cx.subscribe_in(files, window, |root, _, command, window, cx| {
            root.command(command.clone(), window, cx)
        }),
        cx.subscribe_in(search, window, |root, _, command, window, cx| {
            root.command(command.clone(), window, cx)
        }),
        cx.subscribe_in(editor, window, |root, _, event, _window, cx| match event {
            EditorEvent::Snapshot(snapshot) => {
                root.group
                    .update(cx, |group, cx| group.publish(*snapshot.clone(), cx));
                root.synchronize_group(cx);
                #[cfg(not(target_family = "wasm"))]
                if root.native_smoke_requested {
                    root.native_smoke_requested = false;
                    crate::window_host::run_native_smoke(root, _window, cx);
                }
                root.apply_remote_workbench(cx);
            }
            EditorEvent::Idle => {
                // 入力中に保留した共有の active は、この中の `receive_snapshot` →
                // `accept_snapshot` で反映される。
                root.synchronize_group(cx);
                root.apply_remote_workbench(cx);
                root.apply_remote_session_view(cx);
                root.sync_session_view_stale(cx);
                // Editor の処理中に見送った再同期を、Idle で実行する。
                if root.session_view_resync_pending {
                    root.resync_remote_session_view(cx);
                }
            }
            EditorEvent::Status(message) => {
                root.set_status(message.clone(), cx);
                root.apply_remote_workbench(cx);
                root.apply_remote_session_view(cx);
                root.sync_session_view_stale(cx);
            }
            EditorEvent::WorkspaceSearch(query) => {
                root.search
                    .update(cx, |search, cx| search.start(query.clone(), cx));
                root.shell.update(cx, |shell, cx| {
                    shell.open_view_in_zone(ZonePosition::Left, id::VIEW_SEARCH.into(), cx)
                });
            }
        }),
        cx.subscribe(conversation, |root, _, event, cx| {
            root.handle_conversation_event(event.clone(), cx);
        }),
        cx.observe(editor, |root, editor, cx| {
            let editor = editor.read(cx);
            let cursor = editor.cursor_line_column();
            root.shell.update(cx, |shell, cx| {
                if shell.session.cursor != cursor {
                    shell.session.cursor = cursor;
                    cx.notify();
                }
            });
            root.sync_preview(cx);
            root.schedule_persist(cx);
        }),
        cx.observe(shell, |root, _, cx| {
            root.record_window_layout(cx);
            root.sync_preview(cx);
            // Layout のターミナルタブと実体を一致させ、表示中のタブだけ自動起動する。
            root.sync_resource_tabs(cx);
            root.sync_resource_manager_visibility(cx);
            root.schedule_persist(cx);
        }),
    ]
}
