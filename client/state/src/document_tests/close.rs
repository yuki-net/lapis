use super::*;

#[test]
fn internal_document_selection_and_idle_polls_do_not_persist_window_activity() {
    use std::sync::atomic::Ordering;
    let repository = Arc::new(MemoryRepository::default());
    let state = Arc::new(MemoryState::default());
    let mut editor = session(repository, state.clone());
    let root = editor.active_document_id().unwrap().clone();
    editor.new_document();
    let child = editor.active_document_id().unwrap().clone();
    let before = state.saves.load(Ordering::Relaxed);
    let persisted = state.load().unwrap();

    // 同じ対象の反復と、Root / 子の交互送信の両方で保存を増やさない。
    for id in [&root, &root, &child, &root, &child] {
        assert!(editor.select_document_for_operation(id));
        editor.poll_external_changes();
        assert_eq!(editor.active_document_id(), Some(id));
        assert_eq!(state.saves.load(Ordering::Relaxed), before);
        assert_eq!(state.load().unwrap(), persisted);
    }
    assert!(!editor.select_document_for_operation(&DocumentId::new("closed")));
    assert_eq!(editor.active_document_id(), Some(&child));
    assert_eq!(state.saves.load(Ordering::Relaxed), before);

    // 実際の選択・編集・表示状態更新の保存は維持する。
    assert!(editor.activate_document(&root));
    assert_eq!(state.saves.load(Ordering::Relaxed), before + 1);
    assert_eq!(
        state.load().unwrap().unwrap().active_document_id,
        Some(root.clone())
    );
    assert!(editor.select_document_for_operation(&child));
    editor.replace_range(0..0, "child draft").unwrap();
    assert_eq!(state.saves.load(Ordering::Relaxed), before + 2);
    assert_eq!(editor.active_text().unwrap(), "child draft");
    assert!(editor.select_document_for_operation(&root));
    assert!(editor.active_text().unwrap().is_empty());
    editor.update_active_view(0..0, 0, 0., 10.);
    assert_eq!(state.saves.load(Ordering::Relaxed), before + 3);
}

#[test]
fn lease_claim_release_and_foreign_owner_update_the_active_document() {
    let repository = Arc::new(MemoryRepository::default());
    let connection = Arc::new(MemoryDocuments::new(repository.clone()));
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(MemoryState::default()),
        connection.clone(),
    );
    editor.new_document();
    assert!(!editor.active_is_owner());
    assert!(!editor.active_is_read_only());

    editor.claim_active().unwrap();
    assert!(editor.active_is_owner());
    assert_eq!(
        editor.active_owner().map(|owner| owner.as_str()),
        Some("test-session")
    );
    assert!(!editor.active_is_read_only());

    // 他の Session が所有する snapshot では読み取り専用になる。
    *connection.owner.lock().unwrap() = Some(protocol_types::editor_core::SessionId::new(
        "another-session",
    ));
    editor.refresh_documents().unwrap();
    assert!(editor.active_is_read_only());
    assert_eq!(
        editor.active_owner().map(|owner| owner.as_str()),
        Some("another-session")
    );

    // 取得操作は他の Session から編集権を奪う。
    editor.claim_active().unwrap();
    assert!(editor.active_is_owner());
    assert!(!editor.active_is_read_only());

    editor.release_active().unwrap();
    assert!(!editor.active_is_owner());
    assert!(editor.active_owner().is_none());
}

#[test]
fn close_failure_display_uses_readable_stage_and_document_ids() {
    let persistence_failure = DocumentCloseFailure {
        progress: DocumentCloseProgress {
            closed: vec![DocumentId::new("doc-a"), DocumentId::new("doc-b")],
        },
        failed: None,
        remaining: Vec::new(),
        stage: DocumentCloseStage::Persistence,
        error: DocumentError::io("view state failed"),
    };
    assert_eq!(
        persistence_failure.to_string(),
        "保存段階で失敗しました（対象: なし、閉鎖済み: doc-a, doc-b）: view state failed"
    );

    let close_failure = DocumentCloseFailure {
        progress: DocumentCloseProgress::default(),
        failed: Some(DocumentId::new("doc-c")),
        remaining: vec![DocumentId::new("doc-d")],
        stage: DocumentCloseStage::Close,
        error: DocumentError::io("close rejected"),
    };
    assert_eq!(
        close_failure.to_string(),
        "閉鎖段階で失敗しました（対象: doc-c、閉鎖済み: なし）: close rejected"
    );
}

#[test]
fn partial_close_reports_commits_and_retry_uses_remaining_attachments() {
    for failed_index in [0, 2] {
        let repository = Arc::new(MemoryRepository::default());
        let connection = Arc::new(MemoryDocuments::new(repository.clone()));
        let mut editor = EditorSession::new_empty(
            repository,
            Arc::new(FixedDialog {
                workspace: None,
                save: None,
            }),
            Arc::new(MemoryState::default()),
            connection.clone(),
        );
        for _ in 0..3 {
            editor.new_document();
        }
        let ids = editor
            .tabs()
            .iter()
            .map(|tab| tab.id.clone())
            .collect::<Vec<_>>();
        let plan = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    DocumentCloseDisposition::PreserveChanges,
                    connection.attach(id).unwrap().document.revision(),
                )
            })
            .collect::<Vec<_>>();
        connection.faults.lock().unwrap().fail_close = Some((ids[failed_index].clone(), false));
        let failure = editor.close_documents(&plan).unwrap_err();
        assert_eq!(failure.stage, DocumentCloseStage::Close);
        assert_eq!(failure.progress.closed, ids[..failed_index]);
        assert_eq!(failure.failed.as_ref(), Some(&ids[failed_index]));
        assert_eq!(failure.remaining, ids[failed_index + 1..]);
        assert_eq!(
            editor
                .tabs()
                .iter()
                .map(|tab| tab.id.clone())
                .collect::<Vec<_>>(),
            ids[failed_index..]
        );
        let faults = connection.faults.lock().unwrap();
        for id in &ids[..failed_index] {
            assert!(!faults.attached.contains(id));
        }
        for id in &ids[failed_index..] {
            assert!(faults.attached.contains(id));
        }
        drop(faults);
        connection.faults.lock().unwrap().fail_close = None;
        editor.close_documents(&plan[failed_index..]).unwrap();
        assert!(editor.tabs().is_empty());
        assert!(connection.faults.lock().unwrap().attached.is_empty());
        assert_eq!(connection.faults.lock().unwrap().closed, ids);
        assert!(editor.close_documents(&plan).is_err());
        assert!(connection.faults.lock().unwrap().attached.is_empty());
        // closeは正本の削除ではない。
        assert_eq!(connection.documents.lock().unwrap().len(), 3);
    }
}

#[test]
fn close_commit_survives_persistence_and_snapshot_failures() {
    let repository = Arc::new(MemoryRepository::default());
    let state = Arc::new(MemoryState::default());
    let connection = Arc::new(MemoryDocuments::new(repository.clone()));
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state.clone(),
        connection.clone(),
    );
    editor.new_document();
    let closed = editor.active_document_id().unwrap().clone();
    let revision = editor.active_revision();
    editor.new_document();
    let retained = editor.active_document_id().unwrap().clone();
    state.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    let failure = editor
        .close_documents(&[(
            closed.clone(),
            DocumentCloseDisposition::PreserveChanges,
            revision,
        )])
        .unwrap_err();
    assert_eq!(failure.stage, DocumentCloseStage::Persistence);
    assert_eq!(failure.progress.closed, vec![closed.clone()]);
    assert!(failure.failed.is_none());
    connection.faults.lock().unwrap().fail_attach = true;
    assert!(editor.refresh_documents().is_err());
    assert_eq!(
        editor
            .document_caches()
            .iter()
            .map(|cache| cache.id.clone())
            .collect::<Vec<_>>(),
        vec![retained.clone()]
    );
    assert!(!connection.faults.lock().unwrap().attached.contains(&closed));
    connection.faults.lock().unwrap().fail_attach = false;
    state.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    editor.refresh_documents().unwrap();
    editor.persist_documents().unwrap();
    assert_eq!(
        state.load().unwrap().unwrap().open_documents[0].document_id,
        Some(retained)
    );
    assert_eq!(connection.faults.lock().unwrap().closed, vec![closed]);
}

#[test]
fn discard_or_close_response_loss_reconciles_before_fresh_approval() {
    for discard_response_lost in [true, false] {
        let repository = Arc::new(MemoryRepository::default());
        let connection = Arc::new(MemoryDocuments::new(repository.clone()));
        let mut editor = EditorSession::new_empty(
            repository,
            Arc::new(FixedDialog {
                workspace: None,
                save: None,
            }),
            Arc::new(MemoryState::default()),
            connection.clone(),
        );
        editor.new_document();
        editor.replace_range(0..0, "approved draft").unwrap();
        let id = editor.active_document_id().unwrap().clone();
        let revision = editor.active_revision();
        {
            let mut faults = connection.faults.lock().unwrap();
            if discard_response_lost {
                faults.fail_discard_response = true;
            } else {
                faults.fail_close = Some((id.clone(), true));
            }
        }
        let failure = editor
            .close_documents(&[(
                id.clone(),
                DocumentCloseDisposition::DiscardChanges,
                revision,
            )])
            .unwrap_err();
        assert!(failure.progress.closed.is_empty());
        assert_eq!(failure.failed, Some(id.clone()));
        assert_eq!(editor.tabs().len(), 1);
        assert!(!editor.is_dirty());
        assert!(connection.faults.lock().unwrap().attached.contains(&id));
        editor.refresh_documents().unwrap();
        editor
            .close_documents(&[(
                id.clone(),
                DocumentCloseDisposition::PreserveChanges,
                editor.active_revision(),
            )])
            .unwrap();
        assert!(editor.tabs().is_empty());
        assert_eq!(connection.faults.lock().unwrap().discarded, vec![id]);
    }
}

#[test]
fn failed_save_retains_canonical_input_and_recovery_draft_then_retries() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("save-failure.md");
    insert_file(&repository, path.clone(), "base");
    let state = Arc::new(MemoryState::default());
    let connection = Arc::new(MemoryDocuments::new(repository.clone()));
    let mut editor = EditorSession::new_empty(
        repository.clone(),
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state.clone(),
        connection.clone(),
    );
    editor.open_path(path.clone()).unwrap();
    editor.replace_range(0..4, "unsaved input").unwrap();
    let id = editor.active_document_id().unwrap().clone();
    connection.faults.lock().unwrap().fail_save = true;
    assert!(editor.save_document().is_err());
    assert!(editor.is_dirty());
    assert_eq!(editor.active_text().unwrap(), "unsaved input");
    assert_eq!(
        connection.attach(&id).unwrap().document.content_for_save(),
        "unsaved input"
    );
    assert_eq!(
        state.load().unwrap().unwrap().open_documents[0]
            .draft_content
            .as_deref(),
        Some("unsaved input")
    );
    assert!(
        editor
            .close_documents(&[(
                id.clone(),
                DocumentCloseDisposition::PreserveChanges,
                editor.active_revision()
            )])
            .is_err()
    );
    assert!(connection.faults.lock().unwrap().closed.is_empty());
    connection.faults.lock().unwrap().fail_save = false;
    assert_eq!(editor.save_document().unwrap(), DocumentAction::Completed);
    assert!(!editor.is_dirty());
    editor
        .close_documents(&[(
            id,
            DocumentCloseDisposition::PreserveChanges,
            editor.active_revision(),
        )])
        .unwrap();
    assert!(editor.tabs().is_empty());
    assert_eq!(repository.read_file(&path).unwrap().bytes, b"unsaved input");
}

#[test]
fn rejected_optimistic_input_can_be_recovered_without_overwriting_the_shared_document() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("shared.md");
    insert_file(&repository, path.clone(), "newer remote content");
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    let state = Arc::new(MemoryState::default());
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state.clone(),
        documents.clone(),
    );
    editor.open_path(path.clone()).unwrap();
    let original = editor.active_document_id().unwrap().clone();
    editor.recover_draft("all optimistic input 😀").unwrap();
    assert_ne!(editor.active_document_id(), Some(&original));
    assert!(editor.active_path().is_none());
    assert!(editor.is_dirty());
    assert_eq!(editor.active_text().unwrap(), "all optimistic input 😀");
    assert_eq!(
        documents
            .attach(&original)
            .unwrap()
            .document
            .content_for_save(),
        "newer remote content"
    );
    let persisted = state.load().unwrap().unwrap();
    assert_eq!(persisted.open_documents.len(), 2);
    assert_eq!(
        persisted.open_documents[1].draft_content.as_deref(),
        Some("all optimistic input 😀")
    );
    editor.restore_snapshot(persisted).unwrap();
    let recovered = editor
        .tabs()
        .into_iter()
        .find(|tab| tab.path.is_none())
        .unwrap();
    assert_eq!(editor.active_document_id(), Some(&recovered.id));
    assert_eq!(editor.active_text().unwrap(), "all optimistic input 😀");
}

#[test]
fn recovered_document_survives_view_state_persistence_failure() {
    struct FailingState;
    impl WorkspaceStateRepository for FailingState {
        fn load(&self) -> Result<Option<WorkspaceViewState>, WorkspaceError> {
            Ok(None)
        }
        fn save(&self, _: &WorkspaceViewState) -> Result<(), WorkspaceError> {
            Err(WorkspaceError::new("disk full"))
        }
    }

    let repository = Arc::new(MemoryRepository::default());
    let connection = Arc::new(MemoryDocuments::new(repository.clone()));
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(FailingState),
        connection.clone(),
    );
    editor.recover_draft("locally recovered input").unwrap();
    assert_eq!(editor.tabs().len(), 1);
    assert_eq!(editor.active_text().unwrap(), "locally recovered input");
    assert!(editor.is_dirty());
    assert!(editor.restore_warning().unwrap().contains("disk full"));
    let document = editor.active_document_id().unwrap();
    assert_eq!(
        connection
            .attach(document)
            .unwrap()
            .document
            .content_for_save(),
        "locally recovered input"
    );
}
