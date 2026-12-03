use super::*;

#[gpui::test]
fn close_confirmation_covers_running_and_inactive_sessions(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    cx.update(|cx| {
        let (_, backend) = feature();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.requests = TerminalRequests::default();
            assert!(!feature.requires_close_confirmation());
            feature.pending_auto_start = true;
            assert!(feature.requires_close_confirmation());
            feature.pending_auto_start = false;
            feature.bound_resource =
                Some(protocol_types::terminal::TerminalId::new("reconnecting"));
            assert!(feature.requires_close_confirmation());
            feature.bound_resource = None;
            feature
                .terminals
                .push(protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new("terminal-a"),
                    "workspace".into(),
                    TerminalStatus::Exited,
                    TerminalSize::new(80, 24),
                ));
            assert!(!feature.requires_close_confirmation());
            feature.terminals[0].status = TerminalStatus::Running;
            assert!(feature.requires_close_confirmation());
            feature.set_context(
                Some("workspace".into()),
                ConversationId::new("task-b"),
                vec![],
                cx,
            );
            assert!(feature.terminals.is_empty());
            assert!(feature.requires_close_confirmation());
        });
    });
}

#[gpui::test]
fn persistence_summary_ignores_output_and_tracks_restore_metadata(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    cx.update(|cx| {
        let (_, backend) = feature();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, _| {
            feature
                .terminals
                .push(protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new("terminal-a"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            let before = feature.persistence_summaries();
            feature.terminals[0].revision += 1;
            feature.terminals[0]
                .screen
                .scrollback
                .extend((0..1024).map(|_| protocol_types::terminal::TerminalRow::empty(80)));
            assert_eq!(feature.persistence_summaries(), before);
            feature.terminals[0].screen =
                protocol_types::terminal::TerminalScreen::empty(TerminalSize::new(120, 40));
            feature.terminals[0].status = TerminalStatus::Exited;
            let after = feature.persistence_summaries();
            assert_eq!(after[0].id, before[0].id);
            assert_eq!(after[0].cwd, before[0].cwd);
            assert_eq!(after[0].status, TerminalStatus::Exited);
            assert_eq!((after[0].columns, after[0].rows), (120, 40));
            assert_ne!(after, before);
        });
    });
}

#[gpui::test]
fn fixed_terminal_never_falls_back_and_pending_context_is_not_persistable(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    cx.update(|cx| {
        let (_, backend) = feature();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, _| {
            feature
                .terminals
                .push(protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new("first"),
                    "workspace".into(),
                    protocol_types::terminal::TerminalStatus::Running,
                    protocol_types::terminal::TerminalSize::new(80, 24),
                ));
            feature.bind_resource(Some(protocol_types::terminal::TerminalId::new("missing")));
            assert!(feature.active_id().is_none());
            assert!(
                feature
                    .persistence_owner_for(
                        &ConversationId::new("task-a"),
                        Some(std::path::Path::new("workspace"))
                    )
                    .is_none()
            );
            feature.bind_resource(Some(protocol_types::terminal::TerminalId::new("first")));
            assert_eq!(feature.active_id().unwrap().as_str(), "first");
            // 作成直後で保存一覧にまだないIDも、実際の接続先が確定していれば保存できる。
            assert_eq!(
                feature.persistence_owner_for(
                    &ConversationId::new("task-a"),
                    Some(std::path::Path::new("workspace"))
                ),
                Some(ConversationId::new("task-a"))
            );
            assert!(
                feature
                    .persistence_owner_for(
                        &ConversationId::new("task-b"),
                        Some(std::path::Path::new("workspace"))
                    )
                    .is_none()
            );
            assert!(
                feature
                    .persistence_owner_for(
                        &ConversationId::new("task-a"),
                        Some(std::path::Path::new("changed-source"))
                    )
                    .is_none()
            );
            assert_eq!(
                feature.persistence_owner(),
                Some(ConversationId::new("task-a"))
            );
            let token = feature.requests.begin_action();
            assert!(feature.persistence_owner().is_none());
            feature.requests.finish_action(token);
            assert!(feature.persistence_owner().is_some());
            feature.requests.context_unavailable = true;
            assert!(feature.persistence_owner().is_none());
        });
    });
}

#[gpui::test]
fn terminal_uses_declared_settings_and_falls_back_to_previous_values(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    struct Memory(Mutex<protocol_types::settings::SettingsDocument>);
    impl protocol_types::settings::SettingsRepository for Memory {
        fn load(
            &self,
        ) -> Result<
            protocol_types::settings::SettingsDocument,
            protocol_types::settings::SettingsError,
        > {
            Ok(self.0.lock().unwrap().clone())
        }
        fn save(
            &self,
            value: &protocol_types::settings::SettingsDocument,
        ) -> Result<(), protocol_types::settings::SettingsError> {
            *self.0.lock().unwrap() = value.clone();
            Ok(())
        }
    }
    let mut document = protocol_types::settings::SettingsDocument::empty(
        protocol_types::settings::SettingsScope::User,
    );
    document.insert(
        protocol_types::settings::TERMINAL_FONT_SIZE,
        protocol_types::settings::SettingValue::integer(14),
    );
    let settings =
        client_state::SettingsSession::load(Arc::new(Memory(Mutex::new(document)))).unwrap();
    let extensions = settings.extension_contributions();
    let generation = extensions.begin_reload();
    let declaration: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../host/bundled/terminal/contributions.json"
    ))
    .unwrap();
    extensions.apply(generation, serde_json::from_value(serde_json::json!({
        "extensions":[{"id":"snowfairy.terminal","version":"1.0.0","installed":true,"enabled":true,"active":true}],
        "contributions":[{"extension_id":"snowfairy.terminal","declaration":declaration.clone()}]
    })).unwrap()).unwrap();
    let other = settings.extension_contributions();
    let generation = other.begin_reload();
    other.apply(generation, serde_json::from_value(serde_json::json!({
        "extensions":[{"id":"snowfairy.terminal","version":"1.0.0","installed":true,"enabled":true,"active":true}],
        "contributions":[{"extension_id":"snowfairy.terminal","declaration":declaration}]
    })).unwrap()).unwrap();
    let events = extensions.subscribe();
    let settings_watch = settings.subscribe();
    cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let entity = cx.new(|cx| {
            TerminalFeature::new(
                TerminalSession::new(backend),
                None,
                ConversationId::new("task"),
                std::rc::Rc::new(std::cell::RefCell::new(
                    crate::TerminalProfileCatalog::default(),
                )),
                Some(extensions.clone()),
                cx,
            )
        });
        assert_eq!(entity.read(cx).font_size, 14.0);
        extensions
            .update(
                protocol_types::settings::SettingsScope::User,
                &[
                    (
                        "extensions/snowfairy.terminal/font-size",
                        Some(protocol_types::settings::SettingValue::integer(18)),
                    ),
                    (
                        "extensions/snowfairy.terminal/font-family",
                        Some(protocol_types::settings::SettingValue::text("Example Mono")),
                    ),
                    (
                        "extensions/snowfairy.terminal/line-height-percent",
                        Some(protocol_types::settings::SettingValue::integer(140)),
                    ),
                    (
                        "extensions/snowfairy.terminal/caret-shape",
                        Some(protocol_types::settings::SettingValue::text("bar")),
                    ),
                    (
                        "extensions/snowfairy.terminal/default-profile",
                        Some(protocol_types::settings::SettingValue::text("cmd")),
                    ),
                ],
            )
            .unwrap();
        assert!(events.try_recv().is_ok());
        assert!(settings_watch.try_recv().is_ok());
        assert_eq!(
            terminal_number(
                &other.resolved().unwrap(),
                "font-size",
                client_state::ResolvedSettings::terminal_font_size
            ),
            Some(18)
        );
        entity.update(cx, |feature, cx| feature.refresh_extension_settings(cx));
        assert_eq!(entity.read(cx).font_size, 18.0);
        assert_eq!(entity.read(cx).font_family.as_ref(), "Example Mono");
        assert_eq!(entity.read(cx).line_height_percent, 140);
        assert_eq!(
            entity.read(cx).caret_shape,
            protocol_types::settings::TerminalCaretShape::Bar
        );
        assert_eq!(
            entity
                .read(cx)
                .default_profile
                .as_ref()
                .map(|id| id.as_str()),
            Some("cmd")
        );
        extensions
            .update(
                protocol_types::settings::SettingsScope::User,
                &[("extensions/snowfairy.terminal/font-size", None)],
            )
            .unwrap();
        entity.update(cx, |feature, cx| feature.refresh_extension_settings(cx));
        assert_eq!(entity.read(cx).font_size, 14.0);
    });
}
