use super::*;
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use types::terminal::TerminalId;
use types::terminal::{
    TerminalBackend, TerminalDelta, TerminalEvent, TerminalInput, TerminalRow, TerminalRowUpdate,
    TerminalSize, TerminalStatus,
};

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
            feature.bound_resource = Some(types::terminal::TerminalId::new("reconnecting"));
            assert!(feature.requires_close_confirmation());
            feature.bound_resource = None;
            feature
                .terminals
                .push(types::terminal::TerminalSnapshot::empty(
                    types::terminal::TerminalId::new("terminal-a"),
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
                .push(types::terminal::TerminalSnapshot::empty(
                    types::terminal::TerminalId::new("terminal-a"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            let before = feature.persistence_summaries();
            feature.terminals[0].revision += 1;
            feature.terminals[0]
                .screen
                .scrollback
                .extend((0..1024).map(|_| types::terminal::TerminalRow::empty(80)));
            assert_eq!(feature.persistence_summaries(), before);
            feature.terminals[0].screen =
                types::terminal::TerminalScreen::empty(TerminalSize::new(120, 40));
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
                .push(types::terminal::TerminalSnapshot::empty(
                    types::terminal::TerminalId::new("first"),
                    "workspace".into(),
                    types::terminal::TerminalStatus::Running,
                    types::terminal::TerminalSize::new(80, 24),
                ));
            feature.bind_resource(Some(types::terminal::TerminalId::new("missing")));
            assert!(feature.active_id().is_none());
            assert!(
                feature
                    .persistence_owner_for(
                        &ConversationId::new("task-a"),
                        Some(std::path::Path::new("workspace"))
                    )
                    .is_none()
            );
            feature.bind_resource(Some(types::terminal::TerminalId::new("first")));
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
    struct Memory(Mutex<types::settings::SettingsDocument>);
    impl types::settings::SettingsRepository for Memory {
        fn load(
            &self,
        ) -> Result<types::settings::SettingsDocument, types::settings::SettingsError> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn save(
            &self,
            value: &types::settings::SettingsDocument,
        ) -> Result<(), types::settings::SettingsError> {
            *self.0.lock().unwrap() = value.clone();
            Ok(())
        }
    }
    let mut document =
        types::settings::SettingsDocument::empty(types::settings::SettingsScope::User);
    document.insert(
        types::settings::TERMINAL_FONT_SIZE,
        types::settings::SettingValue::integer(14),
    );
    let settings =
        client_state::SettingsSession::load(Arc::new(Memory(Mutex::new(document)))).unwrap();
    let extensions = settings.extension_contributions();
    let generation = extensions.begin_reload();
    let declaration: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../host/bundled/terminal/contributions.json"
    ))
    .unwrap();
    extensions.apply(generation, serde_json::from_value(serde_json::json!({
        "extensions":[{"id":"lapis.terminal","version":"1.0.0","installed":true,"enabled":true,"active":true}],
        "contributions":[{"extension_id":"lapis.terminal","declaration":declaration.clone()}]
    })).unwrap()).unwrap();
    let other = settings.extension_contributions();
    let generation = other.begin_reload();
    other.apply(generation, serde_json::from_value(serde_json::json!({
        "extensions":[{"id":"lapis.terminal","version":"1.0.0","installed":true,"enabled":true,"active":true}],
        "contributions":[{"extension_id":"lapis.terminal","declaration":declaration}]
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
                    super::super::TerminalProfileCatalog::default(),
                )),
                Some(extensions.clone()),
                cx,
            )
        });
        assert_eq!(entity.read(cx).font_size, 14.0);
        extensions
            .update(
                types::settings::SettingsScope::User,
                &[
                    (
                        "extensions/lapis.terminal/font-size",
                        Some(types::settings::SettingValue::integer(18)),
                    ),
                    (
                        "extensions/lapis.terminal/font-family",
                        Some(types::settings::SettingValue::text("Example Mono")),
                    ),
                    (
                        "extensions/lapis.terminal/line-height-percent",
                        Some(types::settings::SettingValue::integer(140)),
                    ),
                    (
                        "extensions/lapis.terminal/caret-shape",
                        Some(types::settings::SettingValue::text("bar")),
                    ),
                    (
                        "extensions/lapis.terminal/default-profile",
                        Some(types::settings::SettingValue::text("cmd")),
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
            types::settings::TerminalCaretShape::Bar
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
                types::settings::SettingsScope::User,
                &[("extensions/lapis.terminal/font-size", None)],
            )
            .unwrap();
        entity.update(cx, |feature, cx| feature.refresh_extension_settings(cx));
        assert_eq!(entity.read(cx).font_size, 14.0);
    });
}

fn model_row(columns: u16, text: &str) -> TerminalRow {
    let mut row = TerminalRow::empty(columns);
    for (column, character) in text.chars().take(columns as usize).enumerate() {
        row.cells[column].text = character.to_string();
    }
    row
}

fn model_delta(revision: u64, size: TerminalSize, text: &str) -> TerminalDelta {
    TerminalDelta {
        revision,
        size,
        changed_rows: vec![TerminalRowUpdate {
            row: 0,
            value: model_row(size.columns, text),
        }],
        cursor: Default::default(),
        modes: Default::default(),
        scrollback: None,
    }
}

#[gpui::test]
fn older_action_or_poll_responses_do_not_restore_terminal_list_or_owner(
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
            let newer = types::terminal::TerminalSnapshot::empty(
                types::terminal::TerminalId::new("newer"),
                "workspace".into(),
                TerminalStatus::Running,
                TerminalSize::new(80, 24),
            );
            let older = types::terminal::TerminalSnapshot::empty(
                types::terminal::TerminalId::new("older"),
                "workspace".into(),
                TerminalStatus::Running,
                TerminalSize::new(80, 24),
            );
            let newer_owners =
                HashMap::from([("newer".to_owned(), Some("owner-newer".to_owned()))]);
            let older_owners =
                HashMap::from([("older".to_owned(), Some("owner-older".to_owned()))]);

            // 新しい応答の後に古い poll が届いても、一覧と owner を戻さない。
            feature.apply_projection(2, vec![newer.clone()], newer_owners.clone());
            feature.apply_projection(1, vec![older.clone()], older_owners.clone());
            assert_eq!(feature.terminals[0].id, newer.id);
            assert_eq!(feature.owners, newer_owners);

            // 新しい poll の後に古い action が届いても同じ。
            feature.apply_projection(4, vec![newer.clone()], newer_owners.clone());
            feature.apply_projection(3, vec![older], older_owners);
            assert_eq!(feature.terminals[0].id, newer.id);
            assert_eq!(feature.owners, newer_owners);
        });
    });
}

#[test]
fn resync_attach_error_keeps_prior_owner_projection() {
    let (mut sessions, backend) = feature();
    let id = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![
            TerminalEvent::Owner {
                owner: Some("session-a".to_owned()),
            },
            // revision gap で再同期に入り、attach はこのテストの backend では失敗する。
            TerminalEvent::Delta(model_delta(5, TerminalSize::new(80, 24), "gap")),
        ],
    );

    assert!(sessions.refresh().is_err());
    assert_eq!(sessions.session.owner(&id), Some("session-a"));
}

#[gpui::test]
fn refresh_errors_project_the_owner_to_the_feature(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;

    cx.update(|cx| {
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(Arc::new(Backend::default())),
                None,
                ConversationId::new("task-a"),
                cx,
            )
        });

        // poll エラー: 別 Terminal の poll が失敗しても、先の owner を UI に投影する。
        let (mut sessions, backend) = feature();
        let first = sessions
            .session
            .start(Path::new("workspace"), 80, 24)
            .unwrap();
        let second = sessions
            .session
            .start(Path::new("workspace"), 80, 24)
            .unwrap();
        backend.events.lock().unwrap().insert(
            first.as_str().to_owned(),
            vec![TerminalEvent::Owner {
                owner: Some("owner-poll".to_owned()),
            }],
        );
        *backend.fail_poll_for.lock().unwrap() = Some(second.as_str().to_owned());
        assert!(
            sessions
                .refresh()
                .map_err(|error| error.to_string())
                .is_err()
        );
        let version = sessions.version();
        let owners = sessions.owners().clone();
        let terminals = sessions.session.terminals().to_vec();
        entity.update(cx, |feature, _| {
            feature.apply_projection(version, terminals, owners);
            assert_eq!(
                feature.owners.get(first.as_str()),
                Some(&Some("owner-poll".to_owned()))
            );
        });

        // 再同期 attach エラー: revision gap の後の attach が失敗しても owner を投影する。
        let (mut sessions, backend) = feature();
        let id = sessions
            .session
            .start(Path::new("workspace"), 80, 24)
            .unwrap();
        backend.events.lock().unwrap().insert(
            id.as_str().to_owned(),
            vec![
                TerminalEvent::Owner {
                    owner: Some("owner-resync".to_owned()),
                },
                TerminalEvent::Delta(model_delta(5, TerminalSize::new(80, 24), "gap")),
            ],
        );
        assert!(
            sessions
                .refresh()
                .map_err(|error| error.to_string())
                .is_err()
        );
        let version = sessions.version();
        let owners = sessions.owners().clone();
        let terminals = sessions.session.terminals().to_vec();
        entity.update(cx, |feature, _| {
            feature.apply_projection(version, terminals, owners);
            assert_eq!(
                feature.owners.get(id.as_str()),
                Some(&Some("owner-resync".to_owned()))
            );
        });
    });
}

#[test]
fn owner_updates_survive_a_later_terminal_poll_error() {
    let (mut sessions, backend) = feature();
    let first = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let second = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    backend.events.lock().unwrap().insert(
        first.as_str().to_owned(),
        vec![TerminalEvent::Owner {
            owner: Some("session-a".to_owned()),
        }],
    );
    *backend.fail_poll_for.lock().unwrap() = Some(second.as_str().to_owned());

    let before = sessions.version();
    assert!(sessions.refresh().is_err());
    // エラーでも部分的な更新を投影できるよう、版は進める。
    assert!(sessions.version() > before);
    assert_eq!(sessions.session.owner(&first), Some("session-a"));
}

#[test]
fn stale_poll_does_not_release_a_newer_poll() {
    let mut requests = TerminalRequests::default();
    let stale = requests.begin_poll().unwrap();
    requests.invalidate();
    let current = requests.begin_poll().unwrap();
    assert!(!requests.finish_poll(stale));
    // 古い応答では現在の poll の pending を解除しない。
    assert!(requests.begin_poll().is_none());
    assert!(requests.finish_poll(current));
    assert!(requests.begin_poll().is_some());
}

#[test]
fn projection_version_bumps_on_actions_and_changes_only() {
    let (mut sessions, backend) = feature();
    let initial = sessions.version();
    let terminals = sessions
        .action(|session| session.start(Path::new("workspace"), 80, 24).map(|_| ()))
        .1;
    let id = terminals.last().unwrap().id.clone();
    let after_start = sessions.version();
    assert!(after_start > initial);

    // 変更が無い refresh では版を進めない。
    assert!(!sessions.refresh().unwrap());
    assert_eq!(sessions.version(), after_start);

    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(
            1,
            TerminalSize::new(80, 24),
            "x",
        ))],
    );
    assert!(sessions.refresh().unwrap());
    assert!(sessions.version() > after_start);
}

#[test]
fn failed_context_admission_suppresses_polling_until_retry_is_admitted() {
    let mut requests = TerminalRequests::default();
    let previous_poll = requests.begin_poll().unwrap();
    requests.invalidate();
    requests.context_unavailable = true;
    assert!(!requests.finish_poll(previous_poll));
    assert!(requests.begin_poll().is_none());
    requests.context_unavailable = false;
    let poll = requests.begin_poll().unwrap();
    assert!(requests.finish_poll(poll));
}

#[test]
fn polling_during_an_action_does_not_drop_the_action_result() {
    let worker = client_runtime::client_adapter::ClientWorker::new(());
    let mut requests = TerminalRequests::default();
    let token = requests.begin_action();
    let poll = requests
        .begin_poll()
        .expect("polling must not wait for a pending action");
    assert!(requests.finish_poll(poll));
    let receive = worker
        .try_request(|_| Err::<(), _>("terminal input failed".to_owned()))
        .unwrap();
    let result = receive
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    assert!(requests.finish_action(token));
    assert_eq!(result.unwrap_err(), "terminal input failed");
}

#[test]
fn stale_actions_do_not_block_polling_and_pending_count_is_tracked() {
    let mut requests = TerminalRequests::default();
    let first = requests.begin_action();
    let second = requests.begin_action();
    assert!(!requests.finish_action(first));
    let poll = requests
        .begin_poll()
        .expect("polling does not wait for actions");
    assert!(requests.begin_poll().is_none());
    assert!(requests.finish_poll(poll));
    requests.gate.invalidate();
    assert!(!requests.finish_action(second));
    assert_eq!(requests.pending_actions, 0);
    let rejected = requests.begin_action();
    assert!(requests.finish_action(rejected));
    assert_eq!(requests.pending_actions, 0);
    assert!(requests.begin_poll().is_some());
}

#[test]
fn action_snapshots_retain_output_consumed_by_a_superseded_poll_even_on_failure() {
    let (mut sessions, backend) = feature();
    let id = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(
            1,
            TerminalSize::new(80, 24),
            "background output",
        ))],
    );
    let mut requests = TerminalRequests::default();
    let poll = requests.begin_poll().unwrap();
    assert!(sessions.refresh().unwrap());
    let action = requests.begin_action();
    let (outcome, terminals) = sessions.action(|_| Err(TerminalError::new("input failed")));
    assert!(requests.finish_poll(poll));
    assert!(requests.finish_action(action));
    assert_eq!(outcome.unwrap_err(), "input failed");
    assert!(
        terminals[0].screen.rows[0]
            .plain_text()
            .starts_with("background output")
    );
    assert!(!sessions.refresh().unwrap());
}

#[test]
fn polls_and_actions_use_independent_response_gates() {
    let mut requests = TerminalRequests::default();
    let poll = requests.begin_poll().unwrap();
    let action = requests.begin_action();
    // poll の結果は action の結果を破棄しない。
    assert!(requests.finish_poll(poll));
    assert!(requests.finish_action(action));
    let next_poll = requests.begin_poll().unwrap();
    assert!(requests.begin_poll().is_none());
    assert!(requests.finish_poll(next_poll));
}

/// 変更通知が来ても Terminal が変化していなければ refresh は false を返す。
/// delta / Owner / Exited が届いたときだけ true になる。
#[test]
fn refresh_reports_only_actual_terminal_changes() {
    let (mut sessions, backend) = feature();
    let id = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let size = TerminalSize::new(80, 24);
    assert!(!sessions.refresh().unwrap(), "イベントが無ければ変化なし");

    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(1, size, "output"))],
    );
    assert!(sessions.refresh().unwrap(), "delta は変化");

    assert!(!sessions.refresh().unwrap(), "取り出した後は変化なし");

    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Owner {
            owner: Some("session-a".to_owned()),
        }],
    );
    assert!(sessions.refresh().unwrap(), "操作権の変化は変化");

    assert!(!sessions.refresh().unwrap(), "変化の無い通知は false");

    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Exited { code: Some(0) }],
    );
    assert!(sessions.refresh().unwrap(), "終了も変化");
    assert!(!sessions.refresh().unwrap());
}

/// 変化のない poll は snapshot を複製せず、投影が不要であることを返す。
#[test]
fn unchanged_poll_returns_no_projection() {
    let (mut sessions, backend) = feature();
    let id = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    assert!(matches!(
        sessions.poll_projection(),
        PollProjection::Unchanged
    ));

    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(
            1,
            TerminalSize::new(80, 24),
            "output",
        ))],
    );
    match sessions.poll_projection() {
        PollProjection::Changed {
            terminals, error, ..
        } => {
            assert!(error.is_none());
            assert_eq!(terminals.len(), 1);
            assert!(
                terminals[0].screen.rows[0]
                    .plain_text()
                    .starts_with("output")
            );
        }
        PollProjection::Unchanged => panic!("delta は投影する"),
    }
    // 適用済みの delta を再度投影しない。
    assert!(matches!(
        sessions.poll_projection(),
        PollProjection::Unchanged
    ));

    // 失敗は現在の投影に重ねて message を出すため、投影として返す。
    *backend.fail_poll_for.lock().unwrap() = Some(id.as_str().to_owned());
    match sessions.poll_projection() {
        PollProjection::Changed {
            error: Some(error), ..
        } => assert_eq!(error, "poll failed"),
        _ => panic!("失敗は message 用に投影する"),
    }
}

/// 非表示タブは N 回に 1 回だけ poll し、表示中は毎回 poll する。
#[test]
fn hidden_tabs_poll_every_nth_notification() {
    let mut throttle = HiddenPollThrottle::default();
    assert!(throttle.admit(true), "表示中は毎回 poll する");
    assert!(throttle.admit(true));

    for _ in 0..(HIDDEN_POLL_INTERVAL - 1) {
        assert!(!throttle.admit(false), "非表示タブは間引く");
    }
    assert!(throttle.admit(false), "N 回目で poll する");

    // 表示に戻したら数え直す。
    throttle.reset();
    assert!(!throttle.admit(false));
    assert!(throttle.admit(true), "表示中は数え直しの後も毎回 poll する");
}

/// 30 分相当の 100ms 通知を数え、アイドル時に payload を作らないことを確かめる。
///
/// 実時間は待たない。回数だけを数えるため、環境によらず同じ結果になる。
#[test]
fn idle_notifications_build_no_projection_payloads() {
    // 30 分 / 100ms = 18000 回。
    const IDLE_NOTIFICATIONS: usize = 18_000;
    let (mut sessions, _) = feature();
    sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let mut throttle = HiddenPollThrottle::default();
    let mut polls = 0;
    for _ in 0..IDLE_NOTIFICATIONS {
        if !throttle.admit(false) {
            continue;
        }
        polls += 1;
        assert!(matches!(
            sessions.poll_projection(),
            PollProjection::Unchanged
        ));
    }
    assert_eq!(sessions.payloads, 0, "アイドル時は snapshot を複製しない");
    // 表示中のタブは毎回 poll するが、それでも payload は作らない。
    for _ in 0..IDLE_NOTIFICATIONS {
        assert!(throttle.admit(true));
        assert!(matches!(
            sessions.poll_projection(),
            PollProjection::Unchanged
        ));
    }
    assert_eq!(sessions.payloads, 0);
    assert_eq!(
        polls,
        IDLE_NOTIFICATIONS / HIDDEN_POLL_INTERVAL as usize,
        "非表示タブの poll は 1/N になる"
    );
}

struct Backend {
    next: AtomicUsize,
    terminated: AtomicUsize,
    events: Mutex<HashMap<String, Vec<TerminalEvent>>>,
    inputs: Mutex<Vec<TerminalId>>,
    sent_inputs: Mutex<Vec<TerminalInput>>,
    input_calls: AtomicUsize,
    /// 0 始まりの input 呼び出し番号。一度だけ失敗させる。
    fail_input_calls: Mutex<Vec<usize>>,
    polls: AtomicUsize,
    fail_poll_for: Mutex<Option<String>>,
    /// 起動時に要求された profile。自動起動と例外操作の検証に使う。
    started_profiles: Mutex<Vec<Option<types::terminal::TerminalProfileId>>>,
    /// 起動時に要求された列数・行数。初回起動サイズの検証に使う。
    started_sizes: Mutex<Vec<(u16, u16)>>,
    /// 再アタッチの回数。起動直後の二重 attach を検証する。
    attach_calls: AtomicUsize,
    /// attach を成功させるか。既定は失敗し、起動時のフォールバックを通す。
    attach_succeeds: std::sync::atomic::AtomicBool,
    /// Host が公開する profile 一覧。
    profiles: Mutex<types::terminal::TerminalProfiles>,
    fail_profiles: std::sync::atomic::AtomicBool,
    /// この backend を使う Client 自身の caller id。
    caller: String,
    /// claim の記録。take over ボタンの検証に使う。
    claims: Mutex<Vec<TerminalId>>,
    /// claim を失敗させるか。
    fail_claim: std::sync::atomic::AtomicBool,
}

impl Default for Backend {
    fn default() -> Self {
        Self {
            next: AtomicUsize::new(0),
            terminated: AtomicUsize::new(0),
            events: Mutex::new(HashMap::new()),
            inputs: Mutex::new(Vec::new()),
            sent_inputs: Mutex::new(Vec::new()),
            input_calls: AtomicUsize::new(0),
            fail_input_calls: Mutex::new(Vec::new()),
            polls: AtomicUsize::new(0),
            fail_poll_for: Mutex::new(None),
            started_profiles: Mutex::new(Vec::new()),
            started_sizes: Mutex::new(Vec::new()),
            attach_calls: AtomicUsize::new(0),
            attach_succeeds: std::sync::atomic::AtomicBool::new(false),
            profiles: Mutex::new(types::terminal::TerminalProfiles::default()),
            fail_profiles: std::sync::atomic::AtomicBool::new(false),
            caller: "test-client".to_owned(),
            claims: Mutex::new(Vec::new()),
            fail_claim: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl TerminalBackend for Backend {
    fn start(&self, cwd: &Path, columns: u16, rows: u16) -> Result<TerminalId, TerminalError> {
        self.start_profile(cwd, columns, rows, None)
    }
    fn start_profile(
        &self,
        _: &Path,
        columns: u16,
        rows: u16,
        profile: Option<&types::terminal::TerminalProfileId>,
    ) -> Result<TerminalId, TerminalError> {
        self.started_profiles.lock().unwrap().push(profile.cloned());
        self.started_sizes.lock().unwrap().push((columns, rows));
        Ok(TerminalId::new(format!(
            "terminal-{}",
            self.next.fetch_add(1, Ordering::Relaxed)
        )))
    }
    fn attach(
        &self,
        cwd: &Path,
        id: &TerminalId,
    ) -> Result<types::terminal::TerminalSnapshot, TerminalError> {
        self.attach_calls.fetch_add(1, Ordering::Relaxed);
        if !self.attach_succeeds.load(Ordering::Relaxed) {
            return Err(TerminalError::new("attach unavailable"));
        }
        let (columns, rows) = self
            .started_sizes
            .lock()
            .unwrap()
            .last()
            .copied()
            .unwrap_or((80, 24));
        Ok(types::terminal::TerminalSnapshot::empty(
            id.clone(),
            cwd.to_owned(),
            TerminalStatus::Running,
            TerminalSize::new(columns, rows),
        ))
    }
    fn profiles(&self, _: &Path) -> Result<types::terminal::TerminalProfiles, TerminalError> {
        if self.fail_profiles.load(Ordering::Relaxed) {
            return Err(TerminalError::new("profiles unavailable"));
        }
        Ok(self.profiles.lock().unwrap().clone())
    }
    fn input(&self, id: &TerminalId, input: &TerminalInput) -> Result<(), TerminalError> {
        self.inputs.lock().unwrap().push(id.clone());
        let call = self.input_calls.fetch_add(1, Ordering::Relaxed);
        let failed = {
            let mut failures = self.fail_input_calls.lock().unwrap();
            failures
                .iter()
                .position(|index| *index == call)
                .map(|position| failures.remove(position))
                .is_some()
        };
        if failed {
            return Err(TerminalError::new("input failed"));
        }
        self.sent_inputs.lock().unwrap().push(input.clone());
        Ok(())
    }
    fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
        Ok(())
    }
    fn poll(&self, id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        self.polls.fetch_add(1, Ordering::Relaxed);
        if self.fail_poll_for.lock().unwrap().as_deref() == Some(id.as_str()) {
            return Err(TerminalError::new("poll failed"));
        }
        Ok(self
            .events
            .lock()
            .unwrap()
            .remove(id.as_str())
            .unwrap_or_default())
    }
    fn terminate(&self, _: &TerminalId) -> Result<(), TerminalError> {
        self.terminated.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn caller_id(&self) -> Option<String> {
        Some(self.caller.clone())
    }
    fn claim(&self, id: &TerminalId) -> Result<(), TerminalError> {
        self.claims.lock().unwrap().push(id.clone());
        if self.fail_claim.load(Ordering::Relaxed) {
            return Err(TerminalError::new("claim failed"));
        }
        // claim が通ると Host は次の poll で自分を owner として通知する。
        self.events
            .lock()
            .unwrap()
            .entry(id.as_str().to_owned())
            .or_default()
            .push(TerminalEvent::Owner {
                owner: Some(self.caller.clone()),
            });
        Ok(())
    }
}

fn feature() -> (TerminalSessions, Arc<Backend>) {
    let backend = Arc::new(Backend::default());
    (
        TerminalSessions::new(
            TerminalSession::new(backend.clone()),
            Some("workspace".into()),
            ConversationId::new("first"),
        ),
        backend,
    )
}

#[gpui::test]
fn terminal_view_draws_rows_reuses_shaped_lines_and_coalesces_notifies(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;

    cx.update(|cx| {
        ui_kit::theme::init(&types::extension_ui::ThemeId::new("lapis.dark"), None, cx);
    });
    let window = cx.add_window(|_, cx| {
        let (_, backend) = feature();
        let mut feature = TerminalFeature::test_new(
            TerminalSession::new(backend),
            Some("workspace".into()),
            ConversationId::new("task-a"),
            cx,
        );
        let mut snapshot = types::terminal::TerminalSnapshot::empty(
            types::terminal::TerminalId::new("first"),
            "workspace".into(),
            TerminalStatus::Running,
            TerminalSize::new(80, 24),
        );
        // ASCII 行と、セル境界と glyph advance がずれやすい日本語行を混在させる。
        snapshot.screen.rows = (0..24)
            .map(|index| {
                if index % 2 == 0 {
                    model_row(80, "hello world")
                } else {
                    let mut row = model_row(80, "こんにちは世界");
                    for (column, cell) in row.cells.iter_mut().enumerate() {
                        if column < 7 && !cell.text.is_empty() {
                            // ワイド文字は 2 セル分を占有する。
                            cell.width = 2;
                        }
                    }
                    row
                }
            })
            .collect();
        feature.terminals.push(snapshot);
        feature
    });

    for _ in 0..2 {
        cx.update_window(window.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear();
        })
        .unwrap();
        cx.run_until_parked();
    }

    // 同じ frame 内の複数 delta は 1 回の notify にまとまり、描画で消費される。
    window
        .update(cx, |feature, _, cx| {
            feature.request_output_render(cx);
            feature.request_output_render(cx);
            assert!(feature.pending_output_render);
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear();
    })
    .unwrap();
    window
        .update(cx, |feature, _, _| {
            assert!(!feature.pending_output_render);
        })
        .unwrap();
}

/// UI 側の状態が条件を満たすまで worker の応答を待つ。
fn settle_ui(
    cx: &mut gpui::TestAppContext,
    mut done: impl FnMut(&mut gpui::TestAppContext) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if done(cx) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "terminal ui did not settle"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.run_until_parked();
        std::thread::yield_now();
    }
}

fn drain_inputs(
    cx: &mut gpui::TestAppContext,
    feature: &gpui::Entity<TerminalFeature>,
    done: impl Fn(&TerminalFeature) -> bool,
) {
    settle_ui(cx, |cx| cx.update(|cx| done(feature.read(cx))));
}

/// 変化のない poll は投影を置き換えず、poll 由来の message だけを片付ける。
#[gpui::test]
fn unchanged_poll_does_not_replace_the_projection(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend, id) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        let id = session.start(Path::new("workspace"), 80, 24).unwrap();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        // 初期 poll は起こさず、変更通知だけで確認する。
        entity.update(cx, |feature, _| {
            feature.auto_start = AutoStart::Finished;
            feature.tab_visible = true;
        });
        (entity, backend, id)
    });
    let before = cx.update(|cx| {
        let feature = entity.read(cx);
        (feature.terminals[0].revision, feature.projections)
    });

    // 完了を観測できるよう、poll 由来の message を先に置く。
    cx.update(|cx| {
        entity.update(cx, |feature, _| {
            feature.message = "poll failed".into();
            feature.message_from_poll = true;
        });
    });
    cx.update(|cx| entity.update(cx, |feature, cx| feature.note_change(cx)));
    settle_ui(cx, |cx| cx.update(|cx| entity.read(cx).message.is_empty()));
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert_eq!(
            feature.projections, before.1,
            "変化のない poll は投影を置き換えない"
        );
        assert_eq!(feature.terminals[0].revision, before.0);
    });

    // 変化があれば従来どおり投影する。
    cx.update(|cx| {
        backend.events.lock().unwrap().insert(
            id.as_str().to_owned(),
            vec![TerminalEvent::Delta(model_delta(
                1,
                TerminalSize::new(80, 24),
                "new output",
            ))],
        );
        entity.update(cx, |feature, cx| feature.note_change(cx));
    });
    settle_ui(cx, |cx| {
        cx.update(|cx| entity.read(cx).projections == before.1 + 1)
    });
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert!(
            feature.terminals[0].screen.rows[0]
                .plain_text()
                .starts_with("new output")
        );
    });
}

/// 非表示タブは通知を間引き、表示に戻した直後に最新の画面へ追いつく。
#[gpui::test]
fn hidden_tab_polls_less_often_and_catches_up_when_shown(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend, id) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        let id = session.start(Path::new("workspace"), 80, 24).unwrap();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, _| feature.auto_start = AutoStart::Finished);
        (entity, backend, id)
    });

    // 非表示タブでは、N 回目までの通知で poll しない。
    for _ in 0..(HIDDEN_POLL_INTERVAL - 1) {
        cx.update(|cx| entity.update(cx, |feature, cx| feature.note_change(cx)));
    }
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            backend.polls.load(Ordering::Relaxed),
            0,
            "非表示タブは通知ごとに poll しない"
        );
        assert_eq!(entity.read(cx).projections, 0);
    });

    // 出力は次の poll（N 回目の通知）で届く。
    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(
            1,
            TerminalSize::new(80, 24),
            "hidden output",
        ))],
    );
    cx.update(|cx| entity.update(cx, |feature, cx| feature.note_change(cx)));
    settle_ui(cx, |cx| cx.update(|cx| entity.read(cx).projections == 1));
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert!(
            feature.terminals[0].screen.rows[0]
                .plain_text()
                .starts_with("hidden output")
        );
    });

    // 表示に戻したら、通知を待たずに最新の画面へ追いつく。
    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(
            2,
            TerminalSize::new(80, 24),
            "visible output",
        ))],
    );
    cx.update(|cx| {
        entity.update(cx, |feature, cx| feature.sync_tab_presence(true, cx));
    });
    settle_ui(cx, |cx| cx.update(|cx| entity.read(cx).projections == 2));
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert!(feature.tab_visible);
        assert!(
            feature.terminals[0].screen.rows[0]
                .plain_text()
                .starts_with("visible output")
        );
    });
}

#[gpui::test]
fn terminal_text_is_batched_and_control_key_flushes_it_immediately(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        session.start(Path::new("workspace"), 80, 24).unwrap();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.send_text("ec".into(), cx);
            feature.send_text("ho".into(), cx);
            assert!(
                backend.sent_inputs.lock().unwrap().is_empty(),
                "text waits for the batch window"
            );
            feature.send_input(
                TerminalInput::Key(types::terminal::TerminalKeyEvent {
                    key: types::terminal::TerminalKey::Enter,
                    modifiers: Default::default(),
                }),
                cx,
            );
        });
        (entity, backend)
    });
    let sent = backend.clone();
    drain_inputs(cx, &entity, move |_| {
        sent.sent_inputs.lock().unwrap().len() == 2
    });
    assert_eq!(
        *backend.sent_inputs.lock().unwrap(),
        vec![
            TerminalInput::Text("echo".into()),
            TerminalInput::Key(types::terminal::TerminalKeyEvent {
                key: types::terminal::TerminalKey::Enter,
                modifiers: Default::default(),
            })
        ]
    );
}

#[gpui::test]
fn terminal_input_failure_shows_error_resyncs_and_retries_without_duplicates(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        session.start(Path::new("workspace"), 80, 24).unwrap();
        // 1 回目の batch で Text だけ受理し、Key と再送 Key を失敗させる。
        *backend.fail_input_calls.lock().unwrap() = vec![1, 2];
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.send_text("ab".into(), cx);
            feature.send_input(
                TerminalInput::Key(types::terminal::TerminalKeyEvent {
                    key: types::terminal::TerminalKey::Character("c".into()),
                    modifiers: types::terminal::TerminalModifiers {
                        control: true,
                        ..Default::default()
                    },
                }),
                cx,
            );
            feature.send_input(TerminalInput::Paste("xy".into()), cx);
        });
        (entity, backend)
    });

    let settled = backend.clone();
    drain_inputs(cx, &entity, move |feature| {
        feature.message.contains("input failed")
            && !feature.resyncing_inputs
            && feature
                .inputs
                .iter()
                .all(|(_, queue)| !queue.has_in_flight())
            && settled.sent_inputs.lock().unwrap().len() == 1
    });
    assert!(
        backend.polls.load(Ordering::Relaxed) >= 1,
        "failure must resynchronize"
    );
    assert_eq!(
        *backend.sent_inputs.lock().unwrap(),
        vec![TerminalInput::Text("ab".into())],
        "accepted text is never retried"
    );

    // 再試行が止まった後でも、次の入力で未送信分を失わずに再開する。
    cx.update(|cx| entity.update(cx, |feature, cx| feature.send_text("z".into(), cx)));
    let recovered = backend.clone();
    drain_inputs(cx, &entity, move |feature| {
        feature.message.is_empty() && recovered.sent_inputs.lock().unwrap().len() == 4
    });
    assert_eq!(
        *backend.sent_inputs.lock().unwrap(),
        vec![
            TerminalInput::Text("ab".into()),
            TerminalInput::Key(types::terminal::TerminalKeyEvent {
                key: types::terminal::TerminalKey::Character("c".into()),
                modifiers: types::terminal::TerminalModifiers {
                    control: true,
                    ..Default::default()
                },
            }),
            TerminalInput::Paste("xy".into()),
            TerminalInput::Text("z".into()),
        ]
    );
}

#[gpui::test]
fn superseded_resync_clears_state_and_still_retries_pending_input(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        session.start(Path::new("workspace"), 80, 24).unwrap();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            let id = feature.active_id().unwrap();
            feature.queue_mut(&id).enqueue_text("ab".into());
            feature.resync_inputs(cx);
            assert!(feature.resyncing_inputs);
            // resize / claim / operate と同じく、再同期の応答前に action を進める。
            feature.requests.begin_action();
        });
        (entity, backend)
    });

    let sent = backend.clone();
    drain_inputs(cx, &entity, move |feature| {
        !feature.resyncing_inputs
            && !feature.input_recovery
            && sent.sent_inputs.lock().unwrap().len() == 1
            && feature.inputs.iter().all(|(_, queue)| !queue.has_pending())
    });
    assert_eq!(
        *backend.sent_inputs.lock().unwrap(),
        vec![TerminalInput::Text("ab".into())],
        "追い越されても未送信入力は失わない"
    );

    // フラグが残っていないため、次の再同期も即座に実行できる。
    let polls = backend.polls.load(Ordering::Relaxed);
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            feature.resync_inputs(cx);
        })
    });
    drain_inputs(cx, &entity, |feature| !feature.resyncing_inputs);
    assert!(
        backend.polls.load(Ordering::Relaxed) > polls,
        "再同期が再び実行される"
    );
}

#[test]
fn workspace_switch_isolates_terminal_operations_without_terminating_previous_context() {
    let (mut sessions, backend) = feature();
    let original = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let conversation = ConversationId::new("first");
    assert!(
        sessions
            .switch_context(Some("other".into()), conversation.clone(), &[])
            .is_empty()
    );
    backend.events.lock().unwrap().insert(
        original.as_str().to_owned(),
        vec![TerminalEvent::Delta(model_delta(
            1,
            TerminalSize::new(80, 24),
            "inactive output",
        ))],
    );
    assert!(sessions.refresh().unwrap());
    assert!(sessions.session.terminals().is_empty());
    let current = sessions.session.start(Path::new("other"), 80, 24).unwrap();
    let (result, terminals) = sessions.action(|session| {
        session.input(
            &session.terminals().last().unwrap().id,
            "new workspace input",
        )
    });
    result.unwrap();
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0].id, current);
    assert_eq!(terminals[0].cwd, Path::new("other"));
    assert_eq!(*backend.inputs.lock().unwrap(), vec![current.clone()]);
    assert!(
        sessions
            .switch_context(
                None,
                conversation.clone(),
                &[RestoredTerminal {
                    id: None,
                    cwd: "other".into(),
                    status: TerminalStatus::Running,
                    columns: 80,
                    rows: 24,
                }]
            )
            .is_empty()
    );
    assert!(!sessions.refresh().unwrap());
    let original_snapshot =
        sessions.switch_context(Some("workspace".into()), conversation.clone(), &[]);
    assert_eq!(original_snapshot.len(), 1);
    assert_eq!(original_snapshot[0].id, original);
    assert!(
        original_snapshot[0].screen.rows[0]
            .plain_text()
            .starts_with("inactive output")
    );
    assert_eq!(original_snapshot[0].status, TerminalStatus::Running);
    let current_snapshot = sessions.switch_context(Some("other".into()), conversation, &[]);
    assert_eq!(current_snapshot.len(), 1);
    assert_eq!(current_snapshot[0].id, current);
    assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
}

#[test]
fn workspace_change_rejects_previous_poll_and_switch_results() {
    let (mut sessions, backend) = feature();
    sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let worker = client_runtime::client_adapter::ClientWorker::new(sessions);
    let mut requests = TerminalRequests::default();
    let poll = requests.begin_poll().unwrap();
    let old_snapshot = worker
        .try_request(|sessions| Ok(sessions.session.terminals().to_vec()))
        .unwrap();
    requests.invalidate();
    let switched = requests.begin_action();
    let next_snapshot = worker
        .try_request(|sessions| {
            Ok(sessions.switch_context(Some("other".into()), ConversationId::new("first"), &[]))
        })
        .unwrap();
    assert_eq!(
        old_snapshot
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .len(),
        1
    );
    assert!(!requests.finish_poll(poll));
    let next_poll = requests
        .begin_poll()
        .expect("polling does not wait for the switch action");
    assert!(requests.finish_poll(next_poll));
    assert!(
        next_snapshot
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .is_empty()
    );
    requests.gate.invalidate();
    let closed = requests.begin_action();
    let closed_snapshot = worker
        .try_request(|sessions| {
            Ok(sessions.switch_context(None, ConversationId::new("first"), &[]))
        })
        .unwrap();
    assert!(!requests.finish_action(switched));
    assert!(
        closed_snapshot
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert!(requests.finish_action(closed));
    assert!(requests.begin_poll().is_some());
    assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
}

#[test]
fn conversation_switch_returns_idle_and_restored_terminals_without_new_events() {
    let (mut sessions, backend) = feature();
    let terminal = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let summaries = [RestoredTerminal {
        id: None,
        cwd: "saved".into(),
        status: TerminalStatus::Running,
        columns: 120,
        rows: 30,
    }];
    let restored = sessions.switch_context(
        Some("workspace".into()),
        ConversationId::new("second"),
        &summaries,
    );
    assert!(!sessions.refresh().unwrap());
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].cwd, Path::new("saved"));
    assert_eq!(restored[0].status, TerminalStatus::Exited);
    let resumed =
        sessions.switch_context(Some("workspace".into()), ConversationId::new("first"), &[]);
    assert!(!sessions.refresh().unwrap());
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].id, terminal);
    assert_eq!(resumed[0].status, TerminalStatus::Running);
    assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
}

#[test]
fn rapid_conversation_switches_only_project_the_latest_snapshot() {
    let (mut sessions, backend) = feature();
    let terminal = sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let worker = client_runtime::client_adapter::ClientWorker::new(sessions);
    let mut requests = TerminalRequests::default();
    requests.gate.invalidate();
    let first = requests.begin_action();
    let first_response = worker
        .try_request(|sessions| {
            Ok(sessions.switch_context(
                Some("workspace".into()),
                ConversationId::new("second"),
                &[],
            ))
        })
        .unwrap();
    requests.gate.invalidate();
    let second = requests.begin_action();
    let second_response =
        worker
            .try_request(|sessions| {
                Ok(sessions.switch_context(
                    Some("workspace".into()),
                    ConversationId::new("first"),
                    &[],
                ))
            })
            .unwrap();
    let poll = requests
        .begin_poll()
        .expect("polling does not wait for pending switches");
    assert!(requests.finish_poll(poll));
    assert!(
        first_response
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert!(!requests.finish_action(first));
    let poll = requests
        .begin_poll()
        .expect("polling does not wait for pending switches");
    assert!(requests.finish_poll(poll));
    let terminals = second_response
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert!(requests.finish_action(second));
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0].id, terminal);
    assert_eq!(terminals[0].status, TerminalStatus::Running);
    assert!(requests.begin_poll().is_some());
    assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
}

#[test]
fn switching_conversations_retains_live_terminal_identity() {
    let (mut feature, backend) = feature();
    let terminal = feature
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    feature.switch_context(Some("workspace".into()), ConversationId::new("second"), &[]);
    assert!(feature.session.terminals().is_empty());
    assert!(feature.has_running_process());
    feature.switch_context(Some("workspace".into()), ConversationId::new("first"), &[]);
    assert_eq!(feature.session.terminals()[0].id, terminal);
    assert_eq!(
        feature.session.terminals()[0].status,
        TerminalStatus::Running
    );
    assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
}

#[test]
fn inactive_terminal_output_and_exit_are_consumed() {
    let (mut feature, backend) = feature();
    let terminal = feature
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    feature.switch_context(Some("workspace".into()), ConversationId::new("second"), &[]);
    assert!(feature.live_sessions.load(Ordering::Acquire));
    backend.events.lock().unwrap().insert(
        terminal.as_str().to_owned(),
        vec![
            TerminalEvent::Delta(model_delta(1, TerminalSize::new(80, 24), "background")),
            TerminalEvent::Exited { code: Some(0) },
        ],
    );
    assert!(feature.refresh().unwrap());
    assert!(!feature.live_sessions.load(Ordering::Acquire));
    feature.switch_context(Some("workspace".into()), ConversationId::new("first"), &[]);
    assert!(
        feature.session.terminals()[0].screen.rows[0]
            .plain_text()
            .starts_with("background")
    );
    assert_eq!(
        feature.session.terminals()[0].status,
        TerminalStatus::Exited
    );
}

#[test]
fn summaries_never_replace_live_sessions_and_drop_is_not_termination() {
    let (mut feature, backend) = feature();
    let terminal = feature
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let summaries = [RestoredTerminal {
        id: None,
        cwd: "old".into(),
        status: TerminalStatus::Running,
        columns: 40,
        rows: 10,
    }];
    feature.switch_context(
        Some("workspace".into()),
        ConversationId::new("second"),
        &summaries,
    );
    assert_eq!(
        feature.session.terminals()[0].status,
        TerminalStatus::Exited
    );
    feature.switch_context(
        Some("workspace".into()),
        ConversationId::new("first"),
        &summaries,
    );
    assert_eq!(feature.session.terminals()[0].id, terminal);
    drop(feature);
    assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
}

#[gpui::test]
fn retries_a_temporarily_unavailable_profile_catalog(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let (_, backend) = feature();
        backend.fail_profiles.store(true, Ordering::Relaxed);
        *backend.profiles.lock().unwrap() = types::terminal::TerminalProfiles::new(
            vec![types::terminal::TerminalProfile::new(
                "cmd",
                "Command Prompt",
                "cmd.exe",
            )],
            Some(types::terminal::TerminalProfileId::new("cmd")),
        );
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.default_profile = Some(types::terminal::TerminalProfileId::new("cmd"));
            // 描画前でも、既に表示領域が分かっている状況を再現する。
            feature.pending_size = Some((80, 24));
            feature.sync_tab_presence(true, cx);
        });
        (entity, backend)
    });
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(entity.read(cx).profiles_retry);
        assert!(backend.started_profiles.lock().unwrap().is_empty());
        backend.fail_profiles.store(false, Ordering::Relaxed);
        entity.update(cx, |feature, cx| feature.note_change(cx));
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert!(!feature.profiles_retry);
        assert_eq!(feature.profiles.profiles[0].id.as_str(), "cmd");
    });
    assert_eq!(
        *backend.started_profiles.lock().unwrap(),
        vec![Some(types::terminal::TerminalProfileId::new("cmd"))]
    );
}

#[gpui::test]
fn opening_the_terminal_tab_auto_starts_the_configured_default_profile(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    let opened = cx.update(|cx| {
        let (_, backend) = feature();
        *backend.profiles.lock().unwrap() = types::terminal::TerminalProfiles::new(
            vec![
                types::terminal::TerminalProfile::new("powershell", "PowerShell", "powershell.exe"),
                types::terminal::TerminalProfile::new("cmd", "Command Prompt", "cmd.exe"),
            ],
            Some(types::terminal::TerminalProfileId::new("powershell")),
        );
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        // 設定で選ばれた既定 profile を Host 公開後に解決できるようにする。
        assert!(
            backend.started_profiles.lock().unwrap().is_empty(),
            "表示前には起動しない"
        );
        entity.update(cx, |feature, cx| {
            feature.default_profile = Some(types::terminal::TerminalProfileId::new("cmd"));
            feature.pending_size = Some((80, 24));
            feature.load_profiles(cx);
            feature.sync_tab_presence(true, cx);
        });
        (entity, backend)
    });
    let (entity, backend) = opened;
    cx.run_until_parked();
    cx.update(|cx| {
        entity.update(cx, |feature, _| {
            assert_eq!(feature.terminals.len(), 1, "既定 profile で自動起動する");
        });
    });
    assert_eq!(
        *backend.started_profiles.lock().unwrap(),
        vec![Some(types::terminal::TerminalProfileId::new("cmd"))],
        "設定で選んだ profile を使う"
    );

    // 表示が続くだけでは新しい shell を起動しない。
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            feature.sync_tab_presence(true, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(backend.started_profiles.lock().unwrap().len(), 1);
}

#[gpui::test]
fn auto_start_waits_for_the_viewport_size_and_spawns_with_it(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let (_, backend) = feature();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            // 初回描画前は表示領域が未確定。起動を保留する。
            feature.sync_tab_presence(true, cx);
        });
        (entity, backend)
    });
    cx.run_until_parked();
    assert!(
        backend.started_sizes.lock().unwrap().is_empty(),
        "サイズが分かるまで起動しない"
    );
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            feature.pending_size = Some((132, 43));
            feature.ensure_auto_start(cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        *backend.started_sizes.lock().unwrap(),
        vec![(132, 43)],
        "表示領域のサイズで PTY を起動する"
    );
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert_eq!(
            (
                feature.terminals[0].screen.size.columns,
                feature.terminals[0].screen.size.rows
            ),
            (132, 43)
        );
    });
}

#[gpui::test]
fn show_resource_on_an_already_attached_terminal_does_not_attach_again(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let (_, backend) = feature();
        backend.attach_succeeds.store(true, Ordering::Relaxed);
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.pending_size = Some((100, 30));
            feature.sync_tab_presence(true, cx);
        });
        (entity, backend)
    });
    cx.run_until_parked();
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            assert_eq!(feature.terminals.len(), 1);
            assert_eq!(
                backend.attach_calls.load(Ordering::Relaxed),
                1,
                "起動時に1回だけ attach する"
            );
            let id = feature.terminals[0].id.clone();
            // 起動直後の Started は同じ Terminal を参照する。ここで再アタッチしない。
            feature.selected = None;
            feature.show_resource(id.clone(), cx);
            assert_eq!(feature.selected.as_ref(), Some(&id));
        });
    });
    assert_eq!(
        backend.attach_calls.load(Ordering::Relaxed),
        1,
        "既に手元にある Terminal へは再アタッチしない"
    );
}

#[gpui::test]
fn auto_start_falls_back_to_the_host_default_when_the_setting_is_unknown(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let (_, backend) = feature();
        *backend.profiles.lock().unwrap() = types::terminal::TerminalProfiles::new(
            vec![types::terminal::TerminalProfile::new(
                "powershell",
                "PowerShell",
                "powershell.exe",
            )],
            Some(types::terminal::TerminalProfileId::new("powershell")),
        );
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.default_profile = Some(types::terminal::TerminalProfileId::new("removed"));
            feature.pending_size = Some((80, 24));
            feature.load_profiles(cx);
            feature.sync_tab_presence(true, cx);
        });
        (entity, backend)
    });
    cx.run_until_parked();
    assert_eq!(
        *backend.started_profiles.lock().unwrap(),
        vec![None],
        "存在しない profile は Host 既定へ倒す"
    );
    cx.update(|cx| {
        entity.update(cx, |feature, _| assert_eq!(feature.terminals.len(), 1));
    });
}

#[gpui::test]
fn two_tab_instances_own_independent_sessions_and_closing_one_keeps_the_other(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    // 同じ backend を共有しても、タブごとの実体は別の Session を持つ。
    let (first, second, backend) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut first_session = TerminalSession::new(backend.clone());
        first_session.start(Path::new("workspace"), 80, 24).unwrap();
        let mut second_session = TerminalSession::new(backend.clone());
        second_session
            .start(Path::new("workspace"), 80, 24)
            .unwrap();
        let first = cx.new(|cx| {
            TerminalFeature::test_new(
                first_session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        let second = cx.new(|cx| {
            TerminalFeature::test_new(
                second_session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        for feature in [&first, &second] {
            feature.update(cx, |feature, _| feature.auto_start = AutoStart::Finished);
        }
        (first, second, backend)
    });
    // 2つのタブは別々の Terminal を表示する。
    let ids = cx.update(|cx| {
        (
            first.read(cx).terminals[0].id.clone(),
            second.read(cx).terminals[0].id.clone(),
        )
    });
    assert_ne!(ids.0, ids.1, "タブごとに独立したセッション");

    // 片方のタブを閉じても、もう片方の PTY は終了しない。
    cx.update(|cx| second.update(cx, |feature, cx| feature.close_session(cx)));
    cx.run_until_parked();
    assert_eq!(
        backend.terminated.load(Ordering::Relaxed),
        1,
        "閉じたタブの PTY だけを終了する"
    );
    cx.update(|cx| {
        assert!(!first.read(cx).terminals.is_empty(), "他のタブは残る");
        assert!(second.read(cx).terminals.is_empty());
    });
}

#[gpui::test]
fn closing_the_terminal_tab_terminates_the_session_and_detach_does_not(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        session.start(Path::new("workspace"), 80, 24).unwrap();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, _| feature.auto_start = AutoStart::Finished);
        (entity, backend)
    });
    // Workspace の detach 相当。セッションは残り、PTY も終了しない。
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            feature.set_context(
                Some("other".into()),
                ConversationId::new("task-b"),
                Vec::new(),
                cx,
            );
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            feature.set_context(
                Some("workspace".into()),
                ConversationId::new("task-a"),
                Vec::new(),
                cx,
            );
        });
    });
    cx.run_until_parked();
    assert_eq!(
        backend.terminated.load(Ordering::Relaxed),
        0,
        "コンテキスト切替（detach）では PTY を終了しない"
    );
    cx.update(|cx| {
        entity.update(cx, |feature, _| assert_eq!(feature.terminals.len(), 1));
    });
    // タブを閉じた操作だけがセッションを終了する。
    cx.update(|cx| {
        entity.update(cx, |feature, cx| feature.close_session(cx));
    });
    cx.run_until_parked();
    cx.update(|cx| {
        entity.update(cx, |feature, _| {
            assert!(feature.terminals.is_empty(), "閉じたタブは表示から消える");
        });
    });
    assert_eq!(
        backend.terminated.load(Ordering::Relaxed),
        1,
        "タブを閉じたら PTY も終了する"
    );
}

#[gpui::test]
fn reopening_the_tab_before_the_close_response_still_auto_starts(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let backend = Arc::new(Backend::default());
        let mut session = TerminalSession::new(backend.clone());
        session.start(Path::new("workspace"), 80, 24).unwrap();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                session,
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature.auto_start = AutoStart::Finished;
            feature.pending_size = Some((80, 24));
            feature.close_session(cx);
            // 終了の応答より前にタブを開き直す。
            // ここで pending_auto_start を消費しても、応答後にやり直す。
            feature.sync_tab_presence(true, cx);
            assert!(feature.tab_visible);
        });
        (entity, backend)
    });
    cx.run_until_parked();
    cx.update(|cx| {
        entity.update(cx, |feature, _| {
            assert_eq!(feature.terminals.len(), 1, "表示中のタブを空のまま残さない");
            assert_eq!(feature.auto_start, AutoStart::Finished);
        });
    });
    assert_eq!(
        backend.started_profiles.lock().unwrap().len(),
        2,
        "閉じた後に開き直したタブは既定 profile で起動し直す"
    );
}

#[gpui::test]
fn releasing_a_stale_resource_allows_the_visible_tab_to_auto_start(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let feature = cx.update(|cx| {
        let (_, backend) = feature();
        cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        })
    });
    cx.update(|cx| {
        feature.update(cx, |feature, _| {
            // 前の Task の Terminal を固定参照として持つ。
            feature.bind_resource(Some(types::terminal::TerminalId::new("terminal-a")));
            feature.tab_visible = true;
            feature.auto_start = AutoStart::Finished;
            feature.pending_auto_start = false;

            feature.release_resource();

            // 参照先が消えたら、表示中のタブで改めて自動起動を判定できる。
            assert!(feature.bound_resource.is_none());
            assert_eq!(feature.auto_start, AutoStart::Idle);
            assert!(feature.pending_auto_start);

            // 2 回目以降は状態を変えない。表示中のタブの判定を勝手に戻さない。
            feature.auto_start = AutoStart::Finished;
            feature.pending_auto_start = false;
            feature.release_resource();
            assert_eq!(feature.auto_start, AutoStart::Finished);
            assert!(!feature.pending_auto_start);
        });
    });
}

#[gpui::test]
fn long_session_list_menu_stays_within_the_window(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| ui_kit::theme::init(&types::extension_ui::ThemeId::new("lapis.dark"), None, cx));
    let (feature, visual) = cx.add_window_view(|_, cx| {
        let (_, backend) = feature();
        TerminalFeature::test_new(
            TerminalSession::new(backend),
            Some("workspace".into()),
            ConversationId::new("task-a"),
            cx,
        )
    });
    feature.update(visual, |feature, cx| {
        // 1 行 30px では Window の高さに収まらない件数のセッション一覧を開く。
        feature.terminals = (0..40)
            .map(|index| {
                types::terminal::TerminalSnapshot::empty(
                    types::terminal::TerminalId::new(format!("terminal-{index:02}")),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                )
            })
            .collect();
        feature.context_menu = Some(());
        feature.context_anchor = Some(gpui::point(gpui::px(8.0), gpui::px(8.0)));
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    let bounds = visual
        .debug_bounds("terminal-context-menu")
        .expect("context menu must be drawn");
    // 共通 wrapper の上限（450px）で高さを切り、残りはスクロールさせる。
    assert!(
        bounds.size.height <= gpui::px(450.),
        "メニューの高さは共通の上限に収める"
    );
    assert!(
        bounds.size.height < gpui::px(40. * 30.),
        "全項目を一度に描画せず、高さを制限してスクロールさせる"
    );
}

#[gpui::test]
fn non_owner_notice_is_localized_and_hidden_for_the_owner(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    cx.update(|cx| {
        let (_, backend) = feature();
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature
                .terminals
                .push(types::terminal::TerminalSnapshot::empty(
                    types::terminal::TerminalId::new("terminal-0"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            feature.selected = Some(types::terminal::TerminalId::new("terminal-0"));

            // 別の Client が owner の間だけ案内が出る。
            let owners =
                HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
            feature.apply_projection(1, feature.terminals.clone(), owners);
            assert_eq!(feature.foreign_owner().as_deref(), Some("other-client"));
            // 既定ロケールは en-US。キーが両ロケールで解決される。
            let (notice, paused, takeover) = feature.owner_notice().expect("notice");
            assert_eq!(notice, "other-client is operating");
            assert_eq!(paused, "Your input is paused; output keeps streaming");
            assert_eq!(takeover, "Take over");
            assert!(
                feature
                    .locale
                    .set_active(&ui_kit::localization::LocaleId::new("ja-JP"))
            );
            let (notice, paused, takeover) = feature.owner_notice().expect("notice");
            assert_eq!(notice, "other-client が操作中です");
            assert_eq!(
                paused,
                "あなたの入力は一時停止されます。出力はストリーミングを続けます"
            );
            assert_eq!(takeover, "操作を取り戻す");
            assert!(
                feature
                    .locale
                    .set_active(&ui_kit::localization::LocaleId::new("en-US"))
            );

            // 非 owner の間は入力を backend へ送らない。
            feature.send_input(TerminalInput::Text("ls".to_owned()), cx);
            assert!(feature.inputs.is_empty());
            assert!(backend.inputs.lock().unwrap().is_empty());

            // 自分が owner なら案内は出ない。
            let owners = HashMap::from([("terminal-0".to_owned(), Some("test-client".to_owned()))]);
            feature.apply_projection(2, feature.terminals.clone(), owners);
            assert!(feature.foreign_owner().is_none());
            assert!(feature.owner_notice().is_none());

            // owner がいなければ出ない。
            let owners = HashMap::from([("terminal-0".to_owned(), None)]);
            feature.apply_projection(3, feature.terminals.clone(), owners);
            assert!(feature.foreign_owner().is_none());
        });
    });
}

#[gpui::test]
fn takeover_button_claims_active_terminal_and_notice_disappears_after_owner_event(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        ui_kit::theme::init(&types::extension_ui::ThemeId::new("lapis.dark"), None, cx);
    });
    let backend = Arc::new(Backend::default());
    let (feature, visual) = cx.add_window_view(|_, cx| {
        TerminalFeature::test_new(
            TerminalSession::new(backend.clone()),
            Some("workspace".into()),
            ConversationId::new("task-a"),
            cx,
        )
    });
    feature.update(visual, |feature, cx| {
        feature
            .terminals
            .push(types::terminal::TerminalSnapshot::empty(
                types::terminal::TerminalId::new("terminal-0"),
                "workspace".into(),
                TerminalStatus::Running,
                TerminalSize::new(80, 24),
            ));
        feature.selected = Some(types::terminal::TerminalId::new("terminal-0"));
        let owners = HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
        feature.apply_projection(1, feature.terminals.clone(), owners);
        feature.tab_visible = true;
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    // 非 owner の間は「操作を取り戻す」ボタンが描かれる。
    let button = visual
        .debug_bounds("terminal-takeover")
        .expect("take over button must be drawn while a foreign client owns the terminal");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    // ボタンはアクティブな Terminal へ claim を発行する。
    assert_eq!(
        backend.claims.lock().unwrap().as_slice(),
        &[types::terminal::TerminalId::new("terminal-0")]
    );
    // claim 後の Owner 通知で自分が owner になると案内は消える。
    feature.update(visual, |feature, cx| feature.note_change(cx));
    visual.run_until_parked();
    feature.update(visual, |feature, _| {
        assert!(feature.foreign_owner().is_none());
        assert!(feature.owner_notice().is_none());
    });
    // debug_bounds は過去の selector を保持するため、消えたことの確認は状態で行う。
}

#[gpui::test]
fn failed_takeover_reports_the_error_as_status_message(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let entity = cx.update(|cx| {
        let (_, backend) = feature();
        backend.fail_claim.store(true, Ordering::Relaxed);
        let entity = cx.new(|cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        });
        entity.update(cx, |feature, cx| {
            feature
                .terminals
                .push(types::terminal::TerminalSnapshot::empty(
                    types::terminal::TerminalId::new("terminal-0"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            feature.selected = Some(types::terminal::TerminalId::new("terminal-0"));
            let owners =
                HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
            feature.apply_projection(1, feature.terminals.clone(), owners);
            assert!(feature.foreign_owner().is_some());
            feature.take_over(cx);
        });
        entity
    });
    cx.run_until_parked();
    cx.update(|cx| {
        entity.update(cx, |feature, _| {
            // 失敗は既存の status message に出る。
            assert_eq!(feature.message, "claim failed");
        });
    });
}
