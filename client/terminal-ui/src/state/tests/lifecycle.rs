use super::*;

#[gpui::test]
fn retries_a_temporarily_unavailable_profile_catalog(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let (entity, backend) = cx.update(|cx| {
        let (_, backend) = feature();
        backend.fail_profiles.store(true, Ordering::Relaxed);
        *backend.profiles.lock().unwrap() = protocol_types::terminal::TerminalProfiles::new(
            vec![protocol_types::terminal::TerminalProfile::new(
                "cmd",
                "Command Prompt",
                "cmd.exe",
            )],
            Some(protocol_types::terminal::TerminalProfileId::new("cmd")),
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
            feature.default_profile = Some(protocol_types::terminal::TerminalProfileId::new("cmd"));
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
        vec![Some(protocol_types::terminal::TerminalProfileId::new(
            "cmd"
        ))]
    );
}

#[gpui::test]
fn opening_the_terminal_tab_auto_starts_the_configured_default_profile(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;
    let opened = cx.update(|cx| {
        let (_, backend) = feature();
        *backend.profiles.lock().unwrap() = protocol_types::terminal::TerminalProfiles::new(
            vec![
                protocol_types::terminal::TerminalProfile::new(
                    "powershell",
                    "PowerShell",
                    "powershell.exe",
                ),
                protocol_types::terminal::TerminalProfile::new("cmd", "Command Prompt", "cmd.exe"),
            ],
            Some(protocol_types::terminal::TerminalProfileId::new(
                "powershell",
            )),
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
            feature.default_profile = Some(protocol_types::terminal::TerminalProfileId::new("cmd"));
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
        vec![Some(protocol_types::terminal::TerminalProfileId::new(
            "cmd"
        ))],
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
        *backend.profiles.lock().unwrap() = protocol_types::terminal::TerminalProfiles::new(
            vec![protocol_types::terminal::TerminalProfile::new(
                "powershell",
                "PowerShell",
                "powershell.exe",
            )],
            Some(protocol_types::terminal::TerminalProfileId::new(
                "powershell",
            )),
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
            feature.default_profile =
                Some(protocol_types::terminal::TerminalProfileId::new("removed"));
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
            feature.bind_resource(Some(protocol_types::terminal::TerminalId::new(
                "terminal-a",
            )));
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
