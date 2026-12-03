use super::*;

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
    assert!(sessions.drain().unwrap());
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
    assert!(!sessions.drain().unwrap());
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
fn workspace_change_rejects_previous_drain_and_switch_results() {
    let (mut sessions, backend) = feature();
    sessions
        .session
        .start(Path::new("workspace"), 80, 24)
        .unwrap();
    let worker = client_runtime::client_adapter::ClientWorker::new(sessions);
    let mut requests = TerminalRequests::default();
    let drain = requests.begin_drain().unwrap();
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
    assert!(!requests.finish_drain(drain));
    let next_drain = requests
        .begin_drain()
        .expect("drain does not wait for the switch action");
    assert!(requests.finish_drain(next_drain));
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
    assert!(requests.begin_drain().is_some());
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
    assert!(!sessions.drain().unwrap());
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].cwd, Path::new("saved"));
    assert_eq!(restored[0].status, TerminalStatus::Exited);
    let resumed =
        sessions.switch_context(Some("workspace".into()), ConversationId::new("first"), &[]);
    assert!(!sessions.drain().unwrap());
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
    let drain = requests
        .begin_drain()
        .expect("drain does not wait for pending switches");
    assert!(requests.finish_drain(drain));
    assert!(
        first_response
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert!(!requests.finish_action(first));
    let drain = requests
        .begin_drain()
        .expect("drain does not wait for pending switches");
    assert!(requests.finish_drain(drain));
    let terminals = second_response
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap()
        .unwrap();
    assert!(requests.finish_action(second));
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0].id, terminal);
    assert_eq!(terminals[0].status, TerminalStatus::Running);
    assert!(requests.begin_drain().is_some());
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
    assert!(feature.drain().unwrap());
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
