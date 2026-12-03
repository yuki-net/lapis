use super::fixture::{Fixture, plan};
use super::*;
use std::{sync::mpsc, time::Duration};

#[test]
fn terminal_persistence_rejects_other_conversation_and_pending_context_without_erasing_resources() {
    use protocol_types::terminal::TerminalId;
    let fixture = Fixture::default();
    let mut client = fixture.client();
    let owner = client.conversation.active_id().clone();
    let terminal = client_terminal_state::RestoredTerminal {
        id: Some(TerminalId::new("terminal-a")),
        cwd: PathBuf::from("conversation-a"),
        status: protocol_types::terminal::TerminalStatus::Running,
        columns: 80,
        rows: 24,
    };
    let mut view = Fixture::view();
    view.terminal_owner = Some(owner.clone());
    view.terminals = Some(vec![terminal.clone()]);
    client.persist_view(view).unwrap();
    for invalid_owner in [None, Some(ConversationId::new("conversation-b"))] {
        let mut view = Fixture::view();
        view.terminal_owner = invalid_owner;
        client.persist_view(view).unwrap();
        let record = client.conversation.active_record().unwrap();
        assert_eq!(record.terminals.len(), 1);
        assert_eq!(record.terminals[0].id.as_ref(), terminal.id.as_ref());
    }
    let mut view = Fixture::view();
    view.terminal_owner = Some(owner);
    client.persist_view(view).unwrap();
    assert!(
        client
            .conversation
            .active_record()
            .unwrap()
            .terminals
            .is_empty()
    );
}
#[test]
fn unreadable_terminal_resources_keep_the_stored_list() {
    use protocol_types::terminal::TerminalId;
    let fixture = Fixture::default();
    let mut client = fixture.client();
    let owner = client.conversation.active_id().clone();
    let terminal = client_terminal_state::RestoredTerminal {
        id: Some(TerminalId::new("terminal-a")),
        cwd: PathBuf::from("conversation-a"),
        status: protocol_types::terminal::TerminalStatus::Running,
        columns: 80,
        rows: 24,
    };
    let mut view = Fixture::view();
    view.terminal_owner = Some(owner.clone());
    view.terminals = Some(vec![terminal.clone()]);
    client.persist_view(view).unwrap();

    // 読み戻せなかった Resource がある間は、一覧を空で上書きしない。
    let mut view = Fixture::view();
    view.terminal_owner = Some(owner);
    view.terminals = None;
    client.persist_view(view).unwrap();
    let record = client.conversation.active_record().unwrap();
    assert_eq!(record.terminals, vec![terminal]);
}

#[test]
fn snapshot_workspace_changes_are_forwarded_to_the_conversation_repository() {
    let fixture = Fixture::default();
    let mut client = fixture.client();

    // Workspace を持たない間は set_workspace を送らない。
    let snapshot = client.reconcile_snapshot();
    assert!(snapshot.workspace.is_none());
    assert!(fixture.0.lock().unwrap().workspace_calls.is_empty());

    // 起動後に開いた Workspace は次の snapshot で共有へ接続される。
    client
        .editor
        .open_workspace(PathBuf::from("C:/work/one"))
        .unwrap();
    let snapshot = client.reconcile_snapshot();
    assert_eq!(snapshot.workspace, Some(WorkspaceId::new("workspace")));
    assert_eq!(
        fixture.0.lock().unwrap().workspace_calls.as_slice(),
        &[Some(WorkspaceId::new("workspace"))]
    );

    // 閉じると None が送られ、共有も止まる。
    client.editor.close_workspace().unwrap();
    let snapshot = client.reconcile_snapshot();
    assert!(snapshot.workspace.is_none());
    assert_eq!(
        fixture.0.lock().unwrap().workspace_calls.as_slice(),
        &[Some(WorkspaceId::new("workspace")), None]
    );
}

#[test]
fn restoring_a_remote_workbench_keeps_local_dirty_edits() {
    let fixture = Fixture::default();
    let mut client = fixture.client();
    client.editor.replace_range(0..0, "未保存の入力").unwrap();
    let shared = client_state::SharedWorkspaceView {
        workspace_id: WorkspaceId::new("workspace"),
        open_documents: Vec::new(),
        active_path: None,
        active_document_id: None,
    };
    let error = match client.restore_workbench(shared) {
        Ok(_) => panic!("未保存の変更があるのにHostの状態を適用しました"),
        Err(error) => error,
    };
    assert!(error.contains("未保存"), "予期しないエラー: {error}");
    assert_eq!(client.editor.active_text().unwrap(), "未保存の入力");
    assert!(client.editor.is_dirty());
}

#[test]
fn close_report_keeps_commits_when_view_persistence_or_snapshot_fails() {
    for (persistence_failure, snapshot_failure) in [(true, false), (false, true), (true, true)] {
        let fixture = Fixture::default();
        let mut client = fixture.client();
        let decisions = plan(&client);
        for (id, _, _) in &decisions {
            client.document_owners.insert(id.clone(), 1);
        }
        {
            let mut state = fixture.0.lock().unwrap();
            state.fail_persist = persistence_failure;
            state.fail_attach_after_close = snapshot_failure;
        }
        let report = client.close_documents(&decisions[..1], Fixture::view());
        assert_eq!(report.close.unwrap().closed, vec![decisions[0].0.clone()]);
        assert_eq!(report.persistence.is_err(), persistence_failure);
        assert_eq!(
            report.snapshot.synchronization_error.is_some(),
            snapshot_failure
        );
        assert_eq!(report.snapshot.tabs.len(), 2);
        assert!(
            !report
                .snapshot
                .document_owners
                .contains_key(&decisions[0].0)
        );
        assert!(!fixture.0.lock().unwrap().attached.contains(&decisions[0].0));
        {
            let mut state = fixture.0.lock().unwrap();
            state.fail_attach = false;
            state.fail_attach_after_close = false;
            state.fail_persist = false;
        }
        let fresh = client.snapshot().unwrap();
        assert!(fresh.sequence > report.snapshot.sequence);
        assert_eq!(fresh.tabs.len(), 2);
        assert!(
            client
                .close_documents(&plan(&client), Fixture::view())
                .close
                .is_ok()
        );
        assert!(client.snapshot().unwrap().tabs.is_empty());
        assert_eq!(fixture.0.lock().unwrap().closed.len(), 3);
    }
}

#[test]
fn lost_worker_reply_is_uncertain_even_when_one_close_committed() {
    let fixture = Fixture::default();
    let client = fixture.client();
    let decisions = plan(&client);
    let worker = ClientWorker::new(client);
    let receiver = worker
        .try_request(move |client| -> Result<(), String> {
            client.close_documents(&decisions[..1], Fixture::view());
            panic!("response lost after operation");
        })
        .unwrap();
    assert!(matches!(
        receiver.recv_timeout(Duration::from_secs(2)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    // 返信senderの破棄とworker queueの破棄は別。unwind中に受理された要求も
    // 実行されず切断されることを待ってから、以降の受理拒否を確認する。
    if let Ok(reply) = worker.try_request(|client| client.snapshot()) {
        assert!(matches!(
            reply.recv_timeout(Duration::from_secs(2)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
    assert!(worker.try_request(|client| client.snapshot()).is_err());
    let state = fixture.0.lock().unwrap();
    assert_eq!(state.closed.len(), 1);
    assert_eq!(state.attached.len(), 2);
    assert_eq!(state.documents.len(), 3);
}
