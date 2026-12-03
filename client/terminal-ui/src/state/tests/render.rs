use super::*;

#[gpui::test]
fn terminal_view_draws_rows_reuses_shaped_lines_and_coalesces_notifies(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext;

    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
    });
    let window = cx.add_window(|_, cx| {
        let (_, backend) = feature();
        let mut feature = TerminalFeature::test_new(
            TerminalSession::new(backend),
            Some("workspace".into()),
            ConversationId::new("task-a"),
            cx,
        );
        let mut snapshot = protocol_types::terminal::TerminalSnapshot::empty(
            protocol_types::terminal::TerminalId::new("first"),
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

/// 変化のない drain は投影を置き換えず、drain 由来の message だけを片付ける。
#[gpui::test]
fn unchanged_drain_does_not_replace_the_projection(cx: &mut gpui::TestAppContext) {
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
        // 初期の取り込みは起こさず、変更通知だけで確認する。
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

    // 完了を観測できるよう、drain 由来の message を先に置く。
    cx.update(|cx| {
        entity.update(cx, |feature, _| {
            feature.message = "drain failed".into();
            feature.message_from_drain = true;
        });
    });
    cx.update(|cx| entity.update(cx, |feature, cx| feature.note_change(cx)));
    settle_ui(cx, |cx| cx.update(|cx| entity.read(cx).message.is_empty()));
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert_eq!(
            feature.projections, before.1,
            "変化のない drain は投影を置き換えない"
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

/// 非表示タブも通知のたびに取り込み、表示に戻した直後に最新の画面へ追いつく。
#[gpui::test]
fn hidden_tab_keeps_up_with_pushed_output(cx: &mut gpui::TestAppContext) {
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

    // 出力は通知 1 回で取り込む。非表示でも間引かない。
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
    assert_eq!(
        backend.drains.load(Ordering::Relaxed),
        1,
        "通知 1 回で 1 度だけ取り込む"
    );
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

/// 平常時は上部に案内を出さず、止まったときだけ最小限の通知を出す。
#[gpui::test]
fn notice_appears_only_after_the_terminal_stops(cx: &mut gpui::TestAppContext) {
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

    cx.update(|cx| {
        assert!(entity.read(cx).notice().is_none(), "実行中は案内を出さない");
    });

    backend.events.lock().unwrap().insert(
        id.as_str().to_owned(),
        vec![TerminalEvent::Exited { code: Some(0) }],
    );
    cx.update(|cx| entity.update(cx, |feature, cx| feature.note_change(cx)));
    settle_ui(cx, |cx| cx.update(|cx| entity.read(cx).notice().is_some()));
    cx.update(|cx| {
        let feature = entity.read(cx);
        assert_eq!(feature.notice(), Some(feature.t("terminal.notice.exited")));
    });
}
