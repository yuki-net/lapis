use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn start_background(
    cx: &mut Context<DesktopRoot>,
    settings_session: &client_state::SettingsSession,
    locale_contributions: Option<client_state::ExtensionContributionSession>,
    extension_terminal: bool,
    show_terminal: bool,
    theme_source: u64,
    notifications: Option<client_state::SyncNotifications>,
    has_session_view_watch: bool,
    declaration_cache: Option<client_state::DeclarationCache>,
) {
    // 起動直後はバー配置だけを復元する。拡張宣言は extension_poll が同じ
    // generation でキャッシュから適用するため、ここで世代を進めない。
    if let Some(cache) = declaration_cache {
        cx.spawn(async move |root, cx| {
            let loader = cache.clone();
            let restored = cx
                .background_executor()
                .spawn(async move { loader.load() })
                .await;
            let layout = match restored {
                Ok(restored) => restored.map(|restored| restored.chrome_layout),
                Err(error) => {
                    tracing::warn!(target: "lapis::chrome", "バー配置キャッシュを読めません: {error}");
                    None
                }
            };
            let _ = root.update(cx, |root, cx| {
                if let Some(layout) = layout {
                    root.shell.update(cx, |shell, cx| {
                        shell.shell.chrome.restore_layout(layout);
                        cx.notify();
                    });
                }
                root.chrome_layout_restored = true;
            });
        })
        .detach();
    }
    if let Some(session) = locale_contributions {
        let receiver = session.subscribe();
        let settings_watch = settings_session.subscribe();
        let mut pending_terminal = extension_terminal && show_terminal;
        cx.spawn(async move |root, cx| {
                let mut first = true;
                loop {
                    let mut changed = first;
                    first = false;
                    while receiver.try_recv().is_ok() {
                        changed = true;
                    }
                    while settings_watch.try_recv().is_ok() {
                        changed = true;
                    }
                    let alive = root
                        .update(cx, |root, cx| {
                            if changed {
                                let snapshot = session.snapshot();
                                for entity in root.terminal.borrow().entities() {
                                    entity.update(cx, |terminal, cx| terminal.refresh_extension_settings(cx));
                                }
                                let all_shells = root.group.read(cx).members.values().map(|member| member.shell.clone()).collect::<Vec<_>>();
                                let chrome = snapshot
                                    .as_ref()
                                    .map(|snapshot| {
                                        snapshot
                                            .active_chrome()
                                            .map(|(owner, chrome)| (owner.to_owned(), chrome.clone()))
                                            .collect::<Vec<_>>()
                                    })
                                    .unwrap_or_default();
                                for shell in &all_shells {
                                    shell.update(cx, |shell, cx| {
                                        shell.sync_extension_chrome(
                                            chrome.iter().map(|(owner, chrome)| (owner.as_str(), chrome)),
                                            cx,
                                        )
                                    });
                                }
                                if extension_terminal {
                                    // 稼働中の機能 ID を設定画面へ渡す。ページの表示条件は
                                    // 宣言の feature 名をこの集合で引くだけにする。
                                    let active_features = snapshot
                                        .as_ref()
                                        .map(|snapshot| {
                                            snapshot
                                                .active_views()
                                                .map(|(owner, _)| owner.to_owned())
                                                .collect::<Vec<_>>()
                                        })
                                        .unwrap_or_default();
                                    root.settings.update(cx, |settings, _| {
                                        settings.set_active_extension_features(active_features)
                                    });
                                    let available = extension_view_available(snapshot.as_ref(), "lapis.terminal", "lapis.content.terminal-grid.v1");
                                    let hidden = extension_view_hidden(snapshot.as_ref(), "lapis.terminal", "lapis.content.terminal-grid.v1");
                                    let declaration = snapshot.as_ref().and_then(|snapshot| snapshot.active_view("lapis.terminal", "lapis.content.terminal-grid.v1"));
                                    let shells = root.group.read(cx).members.values().map(|member| member.shell.clone()).collect::<Vec<_>>();
                                    if let Some(snapshot) = snapshot.as_ref() {
                                        let live = snapshot
                                            .extensions()
                                            .iter()
                                            .filter(|extension| extension.active == Some(true))
                                            .map(|extension| extension.id.clone())
                                            .collect::<Vec<_>>();
                                        let catalog = snapshot
                                            .extensions()
                                            .iter()
                                            .map(|extension| extension.id.clone())
                                            .collect::<Vec<_>>();
                                        for shell in &shells {
                                            shell.update(cx, |shell, cx| {
                                                shell.sync_extension_availability(
                                                    live.clone(),
                                                    catalog.clone(),
                                                    cx,
                                                )
                                            });
                                        }
                                    }
                                    if let Some(view) = declaration {
                                        let next = ViewId::new(view.id.clone());
                                        let old = root.terminal_view.clone();
                                        let legacy = ViewId::new(id::VIEW_TERMINAL);
                                        let sources = shells.iter().map(|shell| {
                                            let shell = shell.read(cx);
                                            if shell.can_rekey_extension_view(&old, &next) { Some(old.clone()) }
                                            else if shell.can_rekey_extension_view(&legacy, &next) { Some(legacy.clone()) }
                                            else { None }
                                        }).collect::<Option<Vec<_>>>();
                                        if let Some(sources) = sources.filter(|sources| root.group.read(cx).layout.can_rekey_views(sources, &next)) {
                                            root.group.update(cx, |group, _| group.layout.rekey_views(&sources, &next));
                                            for (shell, source) in shells.iter().zip(&sources) {
                                                if source != &next {
                                                    shell.update(cx, |shell, cx| { shell.rekey_extension_view(source, &next, cx); });
                                                }
                                            }
                                            root.terminal_view = next;
                                        } else {
                                            tracing::warn!("拡張 View ID が既存の View と競合しています");
                                        }
                                    }
                                    // 旧 View ID の付け替えが終わるまで新しい宣言を登録しない。
                                    // 先に登録すると、遷移先 ID が既存宣言と競合して付け替えを拒否する。
                                    if let Some(snapshot) = snapshot.as_ref() {
                                        let declarations = snapshot
                                            .active_views()
                                            .filter_map(|(owner, view)| {
                                                if view.content_type != "lapis.content.terminal-grid.v1" {
                                                    return None;
                                                }
                                                let contribution = types::extension_ui::UiContribution::view(
                                                    view.id.clone(),
                                                    types::extension_ui::UiSlot::BottomDock,
                                                    view.title.clone(),
                                                    owner,
                                                    100,
                                                )
                                                .multiple_instances()
                                                .references_external_resource()
                                                .feature_owned_scroll();
                                                Some((owner.to_owned(), (view.clone(), contribution)))
                                            })
                                            .fold(std::collections::BTreeMap::<String, Vec<_>>::new(), |mut grouped, (owner, view)| {
                                                grouped.entry(owner).or_default().push(view);
                                                grouped
                                            })
                                            .into_iter()
                                            .collect::<Vec<_>>();
                                        for shell in &shells {
                                            if let Err(error) = shell.update(cx, |shell, cx| {
                                                shell.sync_extension_declarations(declarations.clone(), cx)
                                            }) {
                                                tracing::warn!(target: "lapis::extensions", "拡張宣言を登録できませんでした: {error:?}");
                                            }
                                        }
                                    }
                                    let terminal_view = root.terminal_view.clone();
                                    let declaration = declaration.filter(|view| view.id == terminal_view.as_str());
                                    let available = available && declaration.is_some();
                                    for shell in shells {
                                        shell.update(cx, |shell, cx| {
                                            shell.set_view_available(terminal_view.clone(), available, cx);
                                            if let (Some(snapshot), Some(view)) = (snapshot.as_ref(), declaration) {
                                                shell.set_extension_view_command(
                                                    terminal_view.clone(),
                                                    view.open_command.clone().map(Into::into),
                                                    contributed_zone(view.default_zone),
                                                    view.multiple_instances,
                                                    cx,
                                                );
                                                shell.set_extension_view_title(
                                                    terminal_view.clone(),
                                                    snapshot.clone(),
                                                    "lapis.terminal".to_owned(),
                                                    types::localization::MessageId::new(view.title.clone()),
                                                    cx,
                                                );
                                            }
                                            if let Some(hidden) = hidden {
                                                shell.set_view_hidden(terminal_view.clone(), hidden, cx);
                                            }
                                        });
                                    }
                                    if available && pending_terminal {
                                        let zone = declaration.map(|view| contributed_zone(view.default_zone)).unwrap_or(ZonePosition::Bottom);
                                        root.shell.update(cx, |shell, cx| shell.open_view_in_zone(zone, terminal_view.clone(), cx));
                                        pending_terminal = false;
                                    }
                                }
                                let packs = snapshot
                                    .as_ref()
                                    .map(|snapshot| snapshot.core_locales())
                                    .unwrap_or_default();
                                let definitions = snapshot.as_ref().map(|snapshot| {
                                    snapshot.contributions().iter()
                                        .flat_map(|contribution| contribution.declaration.themes.iter())
                                        .map(|theme| {
                                            let parsed = ui_kit::theme::ThemeDefinition::from_json(&theme.definition.to_string())?;
                                            if parsed.id.as_str() != theme.id { return Err("theme id mismatch".to_owned()); }
                                            Ok(parsed)
                                        })
                                        .collect::<Result<Vec<_>, String>>()
                                }).unwrap_or_else(|| Ok(Vec::new()));
                                match definitions {
                                    Ok(definitions) => {
                                        let selected = crate::features::settings_coordinator::SettingsCoordinator::try_shared(cx)
                                            .map(|settings| types::extension_ui::ThemeId::new(settings.read(cx).values.theme().to_owned()))
                                            .unwrap_or_else(|| ui_kit::theme::active_id(cx));
                                        if let Err(id) = ui_kit::theme::replace_source(theme_source, definitions, &selected, cx) {
                                            tracing::warn!(target: "lapis::theme", "テーマ ID が重複しています: {}", id.as_str());
                                        }
                                    }
                                    Err(error) => tracing::warn!(target: "lapis::theme", "テーマ定義が不正です: {error}"),
                                }
                                root.locale_packs = packs.to_vec();
                                let locale = root.group.read(cx).locale.clone();
                                root.shell.update(cx, |shell, cx| {
                                    shell.set_locale_packs(packs, &locale, cx)
                                });
                                root.quick_search.update(cx, |search, cx| {
                                    search.set_locale_packs(packs, &locale, cx)
                                });
                                root.universal_search.update(cx, |search, cx| {
                                    search.set_locale_packs(packs, &locale, cx)
                                });
                                if let Some(update) = &root.update {
                                    update.update(cx, |update, cx| {
                                        update.set_locale_packs(packs, &locale, cx)
                                    });
                                }
                                cx.refresh_windows();
                            }
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                    crate::timer::Timer::after(std::time::Duration::from_millis(200)).await;
                }
            })
            .detach();
    }
    // 共有 view・Workbench・文書の変更通知を、platform 共通の port から受け取る。
    // 1つの task で、届いた種類ごとの適用を順に処理する。
    if let Some(mut notifications) = notifications {
        cx.spawn(async move |root, cx| {
            while let Some(event) = notifications.next().await {
                let alive = root.update(cx, |root, cx| match event {
                    client_state::SyncEvent::SessionView => {
                        root.apply_remote_session_view(cx);
                        root.sync_session_view_stale(cx);
                    }
                    client_state::SyncEvent::Workbench => root.apply_remote_workbench(cx),
                    client_state::SyncEvent::Documents => {
                        // Web の DocumentConnection は同期購読を持たないため、Host からの
                        // 文書変更通知で Editor に再同期を要求する。
                        root.editor.update(cx, |editor, cx| editor.request_sync(cx));
                    }
                });
                if alive.is_err() {
                    return;
                }
            }
        })
        .detach();
    }
    // 起動時に復元した Workspace は、最初の通知を待たずに購読を始める。
    if has_session_view_watch {
        let weak = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |root, cx| root.apply_remote_session_view(cx));
        });
    }
}
