use super::*;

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
            let newer = protocol_types::terminal::TerminalSnapshot::empty(
                protocol_types::terminal::TerminalId::new("newer"),
                "workspace".into(),
                TerminalStatus::Running,
                TerminalSize::new(80, 24),
            );
            let older = protocol_types::terminal::TerminalSnapshot::empty(
                protocol_types::terminal::TerminalId::new("older"),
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
