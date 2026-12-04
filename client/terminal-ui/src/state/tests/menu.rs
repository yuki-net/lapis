use super::*;

#[gpui::test]
fn long_session_list_menu_stays_within_the_window(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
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
                protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new(format!("terminal-{index:02}")),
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
fn every_window_types_and_the_last_one_drives_the_width(cx: &mut gpui::TestAppContext) {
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
                .push(protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new("terminal-0"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            feature.selected = Some(protocol_types::terminal::TerminalId::new("terminal-0"));

            // 別の Client が優先権を持つ間も入力は送れる。
            let owners =
                HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
            feature.apply_projection(1, feature.terminals.clone(), owners);
            assert_eq!(feature.foreign_priority().as_deref(), Some("other-client"));
            assert!(feature.notice().is_none(), "平常時は案内を出さない");
            feature.send_input(TerminalInput::Text("ls".to_owned()), cx);
            assert!(
                feature.inputs.iter().any(|(_, queue)| queue.has_pending()),
                "優先権のないウィンドウからも入力を受け付ける"
            );

            // 自分が優先権を持つときは全体フィットも拡大も要らない。
            let owners = HashMap::from([("terminal-0".to_owned(), Some("test-client".to_owned()))]);
            feature.apply_projection(2, feature.terminals.clone(), owners);
            assert!(feature.foreign_priority().is_none());
            assert!(feature.notice().is_none());
            feature.zoom_in(cx);
            assert_eq!(feature.zoom, 0, "優先ウィンドウは拡大しない");

            // 優先権が他のウィンドウにあるときだけ、全体フィットから拡大できる。
            let owners =
                HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
            feature.apply_projection(3, feature.terminals.clone(), owners);
            feature.zoom_in(cx);
            assert_eq!(feature.zoom, 1);
            feature.zoom_out(cx);
            assert_eq!(feature.zoom, 0);
            feature.zoom_in(cx);
            feature.zoom_reset(cx);
            assert_eq!(feature.zoom, 0);

            // 誰も優先権を持たないときは自分が PTY の幅を決めるため拡大しない。
            let owners = HashMap::from([("terminal-0".to_owned(), None)]);
            feature.apply_projection(4, feature.terminals.clone(), owners);
            feature.zoom_in(cx);
            assert_eq!(feature.zoom, 0, "自分が幅を決めるときは拡大しない");
        });
    });
}

#[gpui::test]
fn clicking_the_terminal_takes_the_width_priority(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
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
            .push(protocol_types::terminal::TerminalSnapshot::empty(
                protocol_types::terminal::TerminalId::new("terminal-0"),
                "workspace".into(),
                TerminalStatus::Running,
                TerminalSize::new(80, 24),
            ));
        feature.selected = Some(protocol_types::terminal::TerminalId::new("terminal-0"));
        let owners = HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
        feature.apply_projection(1, feature.terminals.clone(), owners);
        feature.tab_visible = true;
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    // 優先権のないウィンドウは操作を妨げない。クリックで優先権を取る。
    feature.update(visual, |feature, cx| feature.take_over(cx));
    visual.run_until_parked();
    assert_eq!(
        backend.claims.lock().unwrap().as_slice(),
        &[protocol_types::terminal::TerminalId::new("terminal-0")]
    );
    // claim 後の Owner 通知で自分が優先ウィンドウになる。
    feature.update(visual, |feature, cx| feature.note_change(cx));
    visual.run_until_parked();
    feature.update(visual, |feature, _| {
        assert!(feature.foreign_priority().is_none());
        assert!(feature.notice().is_none());
    });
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
                .push(protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new("terminal-0"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            feature.selected = Some(protocol_types::terminal::TerminalId::new("terminal-0"));
            let owners =
                HashMap::from([("terminal-0".to_owned(), Some("other-client".to_owned()))]);
            feature.apply_projection(1, feature.terminals.clone(), owners);
            assert!(feature.foreign_priority().is_some());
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
