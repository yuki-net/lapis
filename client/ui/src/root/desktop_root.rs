use super::*;

impl DesktopRoot {
    /// Creates a root window's features, shared client worker, and window group.
    /// Installs command, snapshot, persistence, and close subscriptions and focuses the editor.
    pub(crate) fn new(
        session: EditorSession,
        services: DesktopServices,
        initial: InitialView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let factory = crate::app::WindowFactory::new(&session, &services);
        let connection = services.connection.clone();
        let declaration_cache = services.declaration_cache.clone();
        let chrome_layout_restored = declaration_cache.is_none();
        let workbench_watch = services.workbench_watch.clone();
        let session_view = services.session_view.clone();
        let session_view_watch = session_view.as_ref().map(|handle| handle.watch().clone());
        // 共有 view・Workbench・文書の変更通知は platform 共通の port から受け取る。
        let notifications =
            client_state::SyncNotifications::new(session_view.as_ref(), workbench_watch.clone());
        let workbench_revision = workbench_watch
            .as_ref()
            .map(client_state::WorkbenchWatch::revision)
            .unwrap_or_default();
        let terminal_context = services.conversation.active_id().clone();
        let terminal_root = session.workspace_root().map(ToOwned::to_owned);
        let initial_locale = services.settings.settings().locale();
        let document_connection = Some(session.document_connection());
        let initial_workspace = session.workspace_id().cloned();
        // 外部拡張の Client 実装を組み立てる。本体は拡張の型を知らない。
        let actions: std::sync::Arc<dyn crate::composition::ExtensionActions> =
            std::sync::Arc::new(extensions::RootActions::new(cx.entity().downgrade()));
        let mut extensions = (services.extensions)();
        let mut extension_views = Vec::new();
        let mut extension_picker = None;
        for extension in extensions.iter_mut() {
            let built = extension.build(actions.clone(), window, cx);
            extension_views.extend(built.views);
            if built.picker.is_some() {
                extension_picker = built.picker;
            }
        }
        let worktrees = extensions
            .iter()
            .find_map(|extension| extension.worktree_environments());
        #[cfg_attr(target_family = "wasm", allow(unused_mut))]
        let mut document_client = DocumentClient::new(
            session,
            services.conversation,
            worktrees,
            session_view.clone(),
        );
        #[cfg(not(target_family = "wasm"))]
        let extension_contributions = services
            .extension_loader
            .as_ref()
            .map(|_| services.settings.extension_contributions());
        #[cfg(not(target_family = "wasm"))]
        if let (Some(loader), Some(contributions)) = (
            services.extension_loader.clone(),
            extension_contributions.clone(),
        ) {
            let mut loading =
                crate::extension_loading::ExtensionLoading::new(contributions, loader);
            loading.set_workspace(initial_workspace.clone());
            document_client.extension_loading = Some(loading);
        }
        let worker = ClientWorker::new(document_client);
        let process_worker = ClientWorker::new(ProcessWorker::new(
            services.process.clone(),
            initial_workspace.clone(),
        ));
        let editor =
            cx.new(|cx| Editor::new_with_subscription(worker.clone(), document_connection, cx));
        let files = cx.new(|_| FilesFeature::new());
        let resources =
            cx.new(|_| ResourceManagerFeature::new(process_worker, initial_workspace.clone()));
        let search = cx.new(|cx| SearchFeature::new(services.search, cx));
        let conversation = cx.new(|_| ConversationFeature::new());
        let preview = cx.new(|_| PreviewFeature::new());
        // 設定画面より先に供給元の置き場を用意する。Settings はここだけを購読する。
        SettingsSources::init(cx);
        let settings = cx.new(|cx| {
            SettingsFeature::with_web_access(
                cx,
                services.web_access.clone(),
                services.web_access_control.clone(),
            )
        });
        #[cfg(target_family = "wasm")]
        let extension_contributions = client_state::web_host::extension_contributions();
        let locale_contributions = extension_contributions.clone();
        settings.update(cx, |settings, cx| {
            settings.set_extension_contributions(extension_contributions, cx)
        });
        #[cfg(not(target_family = "wasm"))]
        settings.update(cx, |settings, _| {
            settings.set_extension_manager(services.extension_manager.clone());
            settings
                .set_extension_capability_manager(services.extension_capability_manager.clone());
        });
        let update = services
            .updater
            .clone()
            .map(|updater| cx.new(|cx| UpdateFeature::new(updater, cx)));
        let root = cx.entity().downgrade();
        let quick_search = cx.new(|cx| {
            QuickSearch::new(cx, move |event, window, cx| {
                let _ = root.update(cx, |root, cx| {
                    match event {
                        QuickSearchEvent::Execute(command) => root
                            .shell
                            .update(cx, |shell, cx| shell.execute_command(command, window, cx)),
                        QuickSearchEvent::Dismiss => {
                            if let Some(PathRequest::CloseSave(sender)) = root.path_request.take() {
                                let _ = sender.send(Err("保存をキャンセルしました".into()));
                            }
                            root.extension_input = None;
                            root.shell
                                .update(cx, |shell, cx| shell.close_zone(ZonePosition::Right, cx));
                        }
                        QuickSearchEvent::SubmitPath(path) => {
                            root.submit_path(path, cx);
                            root.shell
                                .update(cx, |shell, cx| shell.close_zone(ZonePosition::Right, cx));
                        }
                        QuickSearchEvent::SubmitText(text) => {
                            if let Some(mut input) = root.extension_input.take() {
                                input.submit(&text, window, cx);
                            }
                            root.shell
                                .update(cx, |shell, cx| shell.close_zone(ZonePosition::Right, cx));
                        }
                    }
                    crate::gpui_compat::focus(window, &root.editor.focus_handle(cx), cx);
                });
            })
        });
        let universal_root = cx.entity().downgrade();
        let universal_search = cx.new(|cx| {
            QuickSearch::new(cx, move |event, window, cx| {
                let _ = universal_root.update(cx, |root, cx| {
                    root.close_universal_search(window, cx);
                    if let QuickSearchEvent::Execute(command) = event {
                        root.shell
                            .update(cx, |shell, cx| shell.execute_command(command, window, cx));
                    }
                });
            })
        });
        let mut views = HashMap::<ViewId, AnyView>::from([
            (id::VIEW_FILES.into(), files.clone().into()),
            (id::VIEW_RESOURCES.into(), resources.clone().into()),
            (id::VIEW_SEARCH.into(), search.clone().into()),
            (id::VIEW_PROJECT_TASKS.into(), conversation.clone().into()),
            (id::VIEW_PREVIEW.into(), preview.clone().into()),
            (id::VIEW_SETTINGS.into(), settings.clone().into()),
            (id::VIEW_COMMAND_SEARCH.into(), quick_search.clone().into()),
        ]);
        views.extend(extension_views);
        let descriptors = extensions
            .iter()
            .map(|extension| extension.descriptor())
            .collect::<Vec<_>>();
        let shell = cx.new(|cx| {
            Shell::new(
                editor.clone().into(),
                views,
                features::registry(descriptors),
                cx,
            )
        });
        let extension_terminal = services.extension_terminal;
        let terminal_backend = services.terminal.backend();
        // Terminal を設定の供給元として登録する。
        let terminal_settings = features::terminal::register_settings_source(cx);
        let terminal_context = std::rc::Rc::new(std::cell::RefCell::new(TerminalContext {
            root: terminal_root.clone(),
            conversation: terminal_context,
        }));
        let terminal =
            features::terminal::terminal_lifecycle(crate::features::terminal::TerminalTabSource {
                backend: terminal_backend,
                context: terminal_context,
                settings: terminal_settings,
                extension_settings: if extension_terminal {
                    locale_contributions.clone()
                } else {
                    None
                },
            });
        shell.update(cx, |shell, cx| {
            shell.branch_picker = extension_picker;
            shell.set_locale(initial_locale.clone(), cx);
            if let Some(update) = update.clone() {
                update.update(cx, |update, cx| {
                    update.set_locale(initial_locale.clone(), cx)
                });
            }
            // Terminal を「宣言の供給者＋個体の所有者」として登録する。Shell は
            // 拡張の現在の稼働状態を受け取るまで View を隠す。
            if extension_terminal {
                shell.set_view_available(ViewId::new(id::VIEW_TERMINAL), false, cx);
                shell.set_view_hidden(ViewId::new(id::VIEW_TERMINAL), true, cx);
            }
            shell.register_content_renderer(
                "snowfairy.content.terminal-grid.v1",
                terminal.clone(),
                cx,
            );
            shell.configure_view_lifecycles(terminal.clone(), ViewId::new(id::VIEW_TERMINAL), cx);
            shell.open_view_in_zone(ZonePosition::Left, id::VIEW_PROJECT_TASKS.into(), cx);
            if initial.show_terminal {
                shell.open_view_in_zone(ZonePosition::Bottom, id::VIEW_TERMINAL.into(), cx);
            }
            // 接続時に取得した Host の Workbench で初期表示を復元する（Web のみ値を返す）。
            if let Some(view) = crate::app::SessionViewHandle::restore_view() {
                shell.restore_view(view, cx);
            }
        });
        // Resource Manager は表示中だけ取得する。初期 Layout の表示状態を反映する。
        resources.update(cx, |resources, cx| {
            let visible = shell
                .read(cx)
                .shell
                .view_visible_in_layout(id::VIEW_RESOURCES);
            resources.set_visible(visible, cx);
        });
        let group = cx.new(|_| {
            crate::window_host::WindowGroup::new(
                window,
                editor.clone(),
                shell.clone(),
                initial_locale,
            )
        });
        shell.update(cx, |shell, _| shell.group = Some(group.entity_id()));

        let mut subscriptions = subscriptions::root_subscriptions(
            &group,
            &settings,
            &shell,
            &files,
            &search,
            &conversation,
            &editor,
            window,
            cx,
        );
        let theme_source = NEXT_THEME_SOURCE.fetch_add(1, Ordering::Relaxed);
        subscriptions.push(cx.on_release(move |_, cx| {
            let selected = client_ui_kit::theme::active_id(cx);
            let _ = client_ui_kit::theme::replace_source(theme_source, Vec::new(), &selected, cx);
        }));

        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |root, cx| root.request_close(window, cx))
                .unwrap_or(true)
        });
        subscriptions.push(cx.on_app_quit(|root, cx| {
            let view = root.persisted_view(cx);
            if let Some(handle) = &root.session_view {
                // 終了時に購読を解除し、Host 側に残った参加者を残さない。
                handle.close();
            }
            let worker = root.worker.clone();
            let receiver = worker.request(move |client| client.persist_view(view));
            async move {
                let _worker = worker;
                loop {
                    match receiver.try_recv() {
                        Ok(result) => {
                            if let Err(error) = result {
                                tracing::error!(target: "snowfairy::root", "終了時の保存に失敗しました: {error}");
                            }
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            crate::timer::Timer::after(std::time::Duration::from_millis(16)).await;
                        }
                    }
                }
            }
        }));
        crate::gpui_compat::focus(window, &editor.focus_handle(cx), cx);
        background::start_background(
            cx,
            &services.settings,
            locale_contributions,
            extension_terminal,
            initial.show_terminal,
            theme_source,
            notifications,
            session_view_watch.is_some(),
            declaration_cache.clone(),
        );
        Self {
            group,
            shell,
            terminal,
            terminal_view: ViewId::new(id::VIEW_TERMINAL),
            editor,
            files,
            extensions,
            resources,
            search,
            conversation,
            preview,
            preview_revision: None,
            line_ending_cache: None,
            settings,
            update,
            quick_search,
            universal_search,
            locale_packs: Vec::new(),
            universal_search_open: false,
            universal_previous_focus: None,
            path_request: None,
            extension_input: None,
            _subscriptions: subscriptions,
            double_shift: DoubleShiftDetector::default(),
            worker,
            factory,
            persist_task: None,
            persist_signature: None,
            persist_resource_error: std::cell::Cell::new(None),
            workbench_publish_signature: None,
            session_view,
            session_view_applying: false,
            session_view_pending: false,
            session_view_task: None,
            session_view_stale: false,
            session_view_resync_pending: false,
            #[cfg(not(target_family = "wasm"))]
            native_smoke_requested: initial.native_window_smoke,
            workbench_watch,
            workbench_revision,
            workbench: WorkbenchState::default(),
            connection,
            window_title: None,
            declaration_cache,
            chrome_layout_restored,
        }
    }
}

impl Render for DesktopRoot {
    /// Renders the root shell with application quit and command-search keyboard handlers.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = {
            let session = &self.shell.read(cx).session;
            client_state::window_title(
                Some(session.workspace_name.as_str()),
                session.workspace_id.as_deref(),
            )
        };
        if self.window_title.as_deref() != Some(title.as_str()) {
            window.set_window_title(&title);
            self.window_title = Some(title);
        }
        let panel_height = gpui::px(520.)
            .min((window.viewport_size().height - gpui::px(100.)).max(gpui::px(100.)));
        div()
            .size_full()
            .relative()
            .on_action(cx.listener(|root, _: &crate::app::Quit, window, cx| {
                cx.stop_propagation();
                root.close_application(window, cx);
            }))
            .on_modifiers_changed(cx.listener(
                |root, event: &gpui::ModifiersChangedEvent, window, cx| {
                    if root
                        .double_shift
                        .modifiers_changed(event.modifiers, crate::time::Instant::now())
                    {
                        root.command(UiCommand::QuickSearch, window, cx);
                    }
                },
            ))
            .on_key_down(cx.listener(|root, event: &gpui::KeyDownEvent, _, _| {
                if event.keystroke.key != "shift" {
                    root.double_shift.normal_key_pressed();
                }
            }))
            .child(self.shell.clone())
            .children(self.update.clone())
            .when(self.universal_search_open, |root| {
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt(gpui::px(72.))
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.close_universal_search(window, cx);
                            }),
                        )
                        .child(
                            crate::components::floating_panel(
                                "universal-search",
                                crate::components::SurfaceVariant::Popover,
                                cx,
                            )
                            .debug_selector(|| "universal-search-popup".into())
                            .w(gpui::relative(0.9))
                            .max_w(gpui::px(820.))
                            .h(panel_height)
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(self.universal_search.clone()),
                        ),
                )
            })
    }
}
