use super::*;

#[test]
fn shared_clients_reject_stale_edits_and_refresh_canonical_history() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("shared.md");
    insert_file(&repository, path.clone(), "base");
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    let make_editor = || {
        EditorSession::new_empty(
            repository.clone(),
            Arc::new(FixedDialog {
                workspace: None,
                save: None,
            }),
            Arc::new(MemoryState::default()),
            documents.clone(),
        )
    };
    let mut first = make_editor();
    let mut second = make_editor();
    first.open_path(path.clone()).unwrap();
    second.open_path(path).unwrap();
    assert_eq!(first.active_document_id(), second.active_document_id());
    first.replace_range(0..4, "shared😀").unwrap();
    assert_eq!(
        second.replace_range(0..4, "stale").unwrap_err().kind(),
        DocumentErrorKind::Conflict
    );
    assert_eq!(second.active_text().unwrap(), "shared😀");
    assert!(second.undo());
    first.poll_external_changes();
    assert_eq!(first.active_text().unwrap(), "base");
    assert!(first.redo());
    second.poll_external_changes();
    assert_eq!(second.active_text().unwrap(), "shared😀");
}

#[test]
fn discard_close_does_not_revive_dirty_content_on_reopen() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("discard.md");
    insert_file(&repository, path.clone(), "saved");
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(MemoryState::default()),
        documents.clone(),
    );
    editor.open_path(path.clone()).unwrap();
    let id = editor.active_document_id().unwrap().clone();
    editor.replace_range(0..5, "discarded draft").unwrap();
    let revision = editor.active_revision();
    assert!(
        editor
            .close_document(&id, DocumentCloseDisposition::DiscardChanges)
            .unwrap()
    );
    editor.open_path(path).unwrap();
    assert_eq!(editor.active_document_id(), Some(&id));
    assert_eq!(editor.active_text().unwrap(), "saved");
    assert!(editor.active_revision() > revision);
    assert!(!editor.is_dirty());
    assert!(!editor.can_undo());
    assert!(!documents.attach(&id).unwrap().document.is_dirty());
}

#[test]
fn stale_discard_close_keeps_tab_and_refreshes_newer_canonical_edits() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("discard.md");
    insert_file(&repository, path.clone(), "saved");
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
    editor.open_path(path).unwrap();
    let id = editor.active_document_id().unwrap().clone();
    let old_revision = editor.active_revision();
    let updated = documents
        .edit(&id, old_revision, 0..5, "other clients draft")
        .unwrap();
    assert_eq!(
        editor
            .close_document(&id, DocumentCloseDisposition::DiscardChanges)
            .unwrap_err()
            .kind(),
        DocumentErrorKind::Conflict
    );
    assert_eq!(editor.tabs().len(), 1);
    assert_eq!(editor.active_document_id(), Some(&id));
    assert_eq!(editor.active_text().unwrap(), "other clients draft");
    assert_eq!(editor.active_revision(), updated.document.revision());
    assert!(editor.is_dirty());
    assert_eq!(documents.attach(&id).unwrap().document, updated.document);
    let persisted = state.load().unwrap().unwrap();
    assert_eq!(persisted.open_documents.len(), 1);
    assert_eq!(persisted.open_documents[0].document_id.as_ref(), Some(&id));
    assert_eq!(
        persisted.open_documents[0].draft_content.as_deref(),
        Some("other clients draft")
    );
}

#[test]
fn restored_views_do_not_overwrite_live_canonical_content() {
    let repository = Arc::new(MemoryRepository::default());
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(MemoryState::default()),
        documents,
    );
    editor.new_document();
    editor.replace_range(0..0, "old").unwrap();
    let snapshot = editor.snapshot();
    editor.replace_range(0..3, "new").unwrap();
    editor.restore_snapshot(snapshot).unwrap();
    assert_eq!(editor.active_text().unwrap(), "new");
    assert!(editor.restore_warning().is_some());
    let backup = editor.tabs().into_iter().find(|tab| !tab.active).unwrap();
    assert!(editor.activate_document(&backup.id));
    assert_eq!(editor.active_text().unwrap(), "old");
    assert!(editor.is_dirty());
}
