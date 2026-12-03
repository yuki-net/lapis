use super::*;

#[test]
fn restored_terminal_summaries_never_resume_processes_or_output() {
    let backend = Arc::new(UnavailableTerminalBackend);
    let mut terminals = TerminalSession::new(backend);
    terminals.restore_summaries(&[RestoredTerminal {
        id: None,
        cwd: PathBuf::from("repo"),
        status: TerminalStatus::Running,
        columns: 120,
        rows: 30,
    }]);

    assert_eq!(terminals.terminals().len(), 1);
    assert_eq!(terminals.terminals()[0].status, TerminalStatus::Exited);
    assert!(
        terminals.terminals()[0]
            .screen
            .plain_text()
            .trim()
            .is_empty()
    );
    assert!(!terminals.refresh().unwrap());

    terminals.restore_summaries(&[RestoredTerminal {
        id: Some(TerminalId::new("live-host-terminal")),
        cwd: PathBuf::from("repo"),
        status: TerminalStatus::Running,
        columns: 80,
        rows: 24,
    }]);
    assert_eq!(
        terminals.terminals()[0].status,
        TerminalStatus::Disconnected
    );
    assert!(terminals.refresh().is_err());
    assert_eq!(
        terminals.terminals()[0].status,
        TerminalStatus::Disconnected
    );
}

#[test]
fn terminal_refresh_continues_after_one_attach_failure() {
    let mut terminals = TerminalSession::new(Arc::new(SelectiveAttachBackend));
    terminals.restore_summaries(&[
        RestoredTerminal {
            id: Some(TerminalId::new("unavailable")),
            cwd: PathBuf::from("first"),
            status: TerminalStatus::Running,
            columns: 80,
            rows: 24,
        },
        RestoredTerminal {
            id: Some(TerminalId::new("recoverable")),
            cwd: PathBuf::from("second"),
            status: TerminalStatus::Running,
            columns: 80,
            rows: 24,
        },
    ]);

    let error = terminals
        .refresh()
        .expect_err("the failed attach is reported");
    assert_eq!(error.to_string(), "terminal is still unavailable");
    assert_eq!(
        terminals.terminals()[0].status,
        TerminalStatus::Disconnected
    );
    assert_eq!(terminals.terminals()[1].status, TerminalStatus::Running);
    assert!(
        terminals.terminals()[1].screen.rows[0]
            .plain_text()
            .starts_with("later terminal")
    );
}

#[test]
fn saved_terminal_identity_reattaches_without_starting_a_shell() {
    struct AttachOnly;
    impl TerminalBackend for AttachOnly {
        fn start(&self, _: &Path, _: u16, _: u16) -> Result<TerminalId, TerminalError> {
            panic!("restore must never start a process")
        }
        fn input(&self, _: &TerminalId, _: &TerminalInput) -> Result<(), TerminalError> {
            unreachable!()
        }
        fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
            unreachable!()
        }
        fn poll(&self, _: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
            Ok(Vec::new())
        }
        fn terminate(&self, _: &TerminalId) -> Result<(), TerminalError> {
            unreachable!()
        }
        fn attach(&self, cwd: &Path, id: &TerminalId) -> Result<TerminalSnapshot, TerminalError> {
            assert_eq!(id.as_str(), "host-terminal");
            Ok(TerminalSnapshot {
                id: id.clone(),
                cwd: cwd.to_owned(),
                status: TerminalStatus::Running,
                revision: 7,
                screen: {
                    let mut screen = TerminalScreen::empty(TerminalSize::new(100, 28));
                    screen.rows[0] = model_row(100, "already running");
                    screen
                },
            })
        }
    }
    let mut session = TerminalSession::new(Arc::new(AttachOnly));
    session.restore_summaries(&[RestoredTerminal {
        id: Some(TerminalId::new("host-terminal")),
        cwd: "repo".into(),
        status: TerminalStatus::Running,
        columns: 80,
        rows: 24,
    }]);
    assert_eq!(session.terminals()[0].status, TerminalStatus::Disconnected);
    session.refresh().unwrap();
    assert_eq!(session.terminals()[0].id.as_str(), "host-terminal");
    assert!(
        session.terminals()[0].screen.rows[0]
            .plain_text()
            .starts_with("already running")
    );
    assert_eq!(session.terminals()[0].revision, 7);
    assert_eq!(session.terminals()[0].status, TerminalStatus::Running);
}

#[test]
fn closing_a_terminal_terminates_the_pty_and_drops_it_from_the_session() {
    struct Counting {
        next: std::sync::atomic::AtomicUsize,
        terminated: Mutex<Vec<TerminalId>>,
    }
    impl TerminalBackend for Counting {
        fn start(&self, _: &Path, _: u16, _: u16) -> Result<TerminalId, TerminalError> {
            Ok(TerminalId::new(format!(
                "terminal-{}",
                self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            )))
        }
        fn input(&self, _: &TerminalId, _: &TerminalInput) -> Result<(), TerminalError> {
            Ok(())
        }
        fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
            Ok(())
        }
        fn poll(&self, _: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
            Ok(Vec::new())
        }
        fn terminate(&self, id: &TerminalId) -> Result<(), TerminalError> {
            self.terminated.lock().unwrap().push(id.clone());
            Ok(())
        }
    }

    let backend = Arc::new(Counting {
        next: std::sync::atomic::AtomicUsize::new(0),
        terminated: Mutex::new(Vec::new()),
    });
    let mut session = TerminalSession::new(backend.clone());
    let first = session.start(Path::new("workspace"), 80, 24).unwrap();
    let second = session.start(Path::new("workspace"), 80, 24).unwrap();

    session.terminate_and_forget(&first).unwrap();
    assert_eq!(*backend.terminated.lock().unwrap(), vec![first.clone()]);
    assert_eq!(session.terminals().len(), 1);
    assert_eq!(session.terminals()[0].id, second);

    // 既に終了・切断済みの Terminal は PTY を重ねて終了しない。
    session.terminals_mut_for_tests()[0].status = TerminalStatus::Exited;
    session.terminate_and_forget(&second).unwrap();
    assert_eq!(*backend.terminated.lock().unwrap(), vec![first]);
    assert!(session.terminals().is_empty());
}

#[test]
fn terminal_input_batch_preserves_order_and_reports_applied_on_failure() {
    struct Recording {
        inputs: Mutex<Vec<TerminalInput>>,
        fail_at: Mutex<Option<usize>>,
    }
    impl TerminalBackend for Recording {
        fn start(&self, _: &Path, _: u16, _: u16) -> Result<TerminalId, TerminalError> {
            Ok(TerminalId::new("input-terminal"))
        }
        fn input(&self, _: &TerminalId, input: &TerminalInput) -> Result<(), TerminalError> {
            let mut inputs = self.inputs.lock().unwrap();
            if *self.fail_at.lock().unwrap() == Some(inputs.len()) {
                return Err(TerminalError::new("input rejected"));
            }
            inputs.push(input.clone());
            Ok(())
        }
        fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
            Ok(())
        }
        fn poll(&self, _: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
            Ok(Vec::new())
        }
        fn terminate(&self, _: &TerminalId) -> Result<(), TerminalError> {
            Ok(())
        }
    }

    let backend = Arc::new(Recording {
        inputs: Mutex::new(Vec::new()),
        fail_at: Mutex::new(None),
    });
    let session = TerminalSession::new(backend.clone());
    let id = TerminalId::new("terminal");
    let batch = vec![
        TerminalInput::Text("ab".into()),
        TerminalInput::Key(protocol_types::terminal::TerminalKeyEvent {
            key: protocol_types::terminal::TerminalKey::Enter,
            modifiers: protocol_types::terminal::TerminalModifiers::default(),
        }),
        TerminalInput::Paste("pasted".into()),
    ];

    *backend.fail_at.lock().unwrap() = Some(1);
    let failure = session.input_batch(&id, &batch).unwrap_err();
    assert_eq!(failure.message, "input rejected");
    assert_eq!(failure.applied, 1);
    assert_eq!(*backend.inputs.lock().unwrap(), vec![batch[0].clone()]);

    // 受理済みの Text を再送せず、失敗した Key 以降だけを順序どおり送る。
    *backend.fail_at.lock().unwrap() = None;
    session.input_batch(&id, &batch[failure.applied..]).unwrap();
    assert_eq!(*backend.inputs.lock().unwrap(), batch);
}

#[test]
fn terminal_session_applies_ordered_model_deltas_and_revision() {
    let backend = Arc::new(ScriptedTerminalBackend {
        events: Mutex::new(vec![
            TerminalEvent::Delta(model_delta(1, TerminalSize::new(120, 30), "red")),
            TerminalEvent::Delta(model_delta(2, TerminalSize::new(120, 30), "cursor")),
            TerminalEvent::Delta(model_delta(3, TerminalSize::new(120, 30), "cleared")),
            TerminalEvent::Delta(model_delta(4, TerminalSize::new(120, 30), "e")),
            TerminalEvent::Delta(model_delta(5, TerminalSize::new(120, 30), "é")),
            TerminalEvent::Delta(model_delta(6, TerminalSize::new(120, 30), "done")),
        ]),
    });
    let mut terminals = TerminalSession::new(backend);
    terminals.start(Path::new("repo"), 120, 30).unwrap();

    assert!(terminals.refresh().unwrap());
    let terminal = &terminals.terminals()[0];
    assert_eq!(terminal.screen.rows[0].plain_text().trim_end(), "done");
    assert_eq!(terminal.revision, 6);
}

#[test]
fn terminal_session_resyncs_from_a_snapshot_after_a_delta_gap() {
    let backend = Arc::new(GapRecoveringTerminalBackend {
        events: Mutex::new(vec![TerminalEvent::Delta(model_delta(
            2,
            TerminalSize::new(80, 24),
            "stale delta",
        ))]),
        attach_count: Mutex::new(0),
    });
    let mut terminals = TerminalSession::new(backend);
    terminals.start(Path::new("repo"), 80, 24).unwrap();

    assert!(terminals.refresh().unwrap());
    assert_eq!(terminals.terminals()[0].revision, 2);
    assert_eq!(
        terminals.terminals()[0].screen.rows[0]
            .plain_text()
            .trim_end(),
        "resynced"
    );
}

#[test]
fn terminal_snapshot_atomically_replaces_cache_and_rejects_wrong_or_stale_resources() {
    let backend = Arc::new(ScriptedTerminalBackend {
        events: Mutex::new(Vec::new()),
    });
    let mut session = TerminalSession::new(backend.clone());
    let id = session.start(Path::new("repo"), 80, 24).unwrap();
    let mut snapshot = session.terminals()[0].clone();
    snapshot.revision = 10;
    snapshot.screen.rows[0].cells[0].text = "accepted".to_owned();
    backend
        .events
        .lock()
        .unwrap()
        .push(TerminalEvent::Snapshot(snapshot.clone()));
    assert!(session.refresh().unwrap());
    assert_eq!(
        session.terminals()[0].screen.rows[0].cells[0].text,
        "accepted"
    );
    assert_eq!(session.terminals()[0].revision, 10);
    snapshot.revision = 9;
    snapshot.status = TerminalStatus::Failed;
    backend
        .events
        .lock()
        .unwrap()
        .push(TerminalEvent::Snapshot(snapshot.clone()));
    assert!(!session.refresh().unwrap());
    snapshot.revision = 11;
    snapshot.id = TerminalId::new("foreign");
    backend
        .events
        .lock()
        .unwrap()
        .push(TerminalEvent::Snapshot(snapshot.clone()));
    assert!(!session.refresh().unwrap());
    snapshot.id = id;
    snapshot.screen.rows[0].cells[0].text = "recovered".to_owned();
    snapshot.status = TerminalStatus::Exited;
    backend
        .events
        .lock()
        .unwrap()
        .push(TerminalEvent::Snapshot(snapshot));
    assert!(session.refresh().unwrap());
    assert_eq!(
        session.terminals()[0].screen.rows[0].cells[0].text,
        "recovered"
    );
    assert_eq!(session.terminals()[0].status, TerminalStatus::Exited);
    assert_eq!(session.terminals()[0].revision, 11);
}
