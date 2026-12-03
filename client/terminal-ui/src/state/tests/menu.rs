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
                .push(protocol_types::terminal::TerminalSnapshot::empty(
                    protocol_types::terminal::TerminalId::new("terminal-0"),
                    "workspace".into(),
                    TerminalStatus::Running,
                    TerminalSize::new(80, 24),
                ));
            feature.selected = Some(protocol_types::terminal::TerminalId::new("terminal-0"));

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
                    .set_active(&client_ui_kit::localization::LocaleId::new("ja-JP"))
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
                    .set_active(&client_ui_kit::localization::LocaleId::new("en-US"))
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
    // 非 owner の間は「操作を取り戻す」ボタンが描かれる。
    let button = visual
        .debug_bounds("terminal-takeover")
        .expect("take over button must be drawn while a foreign client owns the terminal");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    // ボタンはアクティブな Terminal へ claim を発行する。
    assert_eq!(
        backend.claims.lock().unwrap().as_slice(),
        &[protocol_types::terminal::TerminalId::new("terminal-0")]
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
