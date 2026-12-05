use super::*;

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
                TerminalInput::Key(protocol_types::terminal::TerminalKeyEvent {
                    key: protocol_types::terminal::TerminalKey::Enter,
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
            TerminalInput::Key(protocol_types::terminal::TerminalKeyEvent {
                key: protocol_types::terminal::TerminalKey::Enter,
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
                TerminalInput::Key(protocol_types::terminal::TerminalKeyEvent {
                    key: protocol_types::terminal::TerminalKey::Character("c".into()),
                    modifiers: protocol_types::terminal::TerminalModifiers {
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
        backend.drains.load(Ordering::Relaxed) >= 1,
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
            TerminalInput::Key(protocol_types::terminal::TerminalKeyEvent {
                key: protocol_types::terminal::TerminalKey::Character("c".into()),
                modifiers: protocol_types::terminal::TerminalModifiers {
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
    let drains = backend.drains.load(Ordering::Relaxed);
    cx.update(|cx| {
        entity.update(cx, |feature, cx| {
            feature.resync_inputs(cx);
        })
    });
    drain_inputs(cx, &entity, |feature| !feature.resyncing_inputs);
    assert!(
        backend.drains.load(Ordering::Relaxed) > drains,
        "再同期が再び実行される"
    );
}
