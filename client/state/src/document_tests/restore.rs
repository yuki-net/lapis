use super::*;

#[test]
fn persisted_draft_without_live_id_never_overwrites_an_existing_canonical_resource() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("shared.md");
    insert_file(&repository, path.clone(), "saved");
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    let original = documents.open(&path).unwrap();
    documents
        .edit(
            &original.id,
            original.document.revision(),
            0..5,
            "remote draft",
        )
        .unwrap();
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(MemoryState::default()),
        documents.clone(),
    );
    editor
        .restore_snapshot(WorkspaceViewState {
            root: None,
            open_documents: vec![DocumentViewState {
                path: path.clone(),
                document_id: Some(DocumentId::new("previous-runtime-id")),
                draft_content: Some("old backup".to_owned()),
                ..DocumentViewState::default()
            }],
            active_path: Some(path),
            active_document_id: None,
        })
        .unwrap();
    assert_eq!(
        documents
            .attach(&original.id)
            .unwrap()
            .document
            .content_for_save(),
        "remote draft"
    );
    assert_eq!(editor.tabs().len(), 2);
    let recovered = editor
        .tabs()
        .iter()
        .find(|tab| tab.id != original.id)
        .unwrap()
        .id
        .clone();
    editor.activate_document(&recovered);
    assert_eq!(editor.active_text().unwrap(), "old backup");
    assert!(editor.active_path().is_none());
}

#[test]
fn restore_missing_file_recovers_draft_as_canonical_untitled_and_persists_it() {
    let repository = Arc::new(MemoryRepository::default());
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    let state = Arc::new(MemoryState::default());
    let path = PathBuf::from("deleted.md");
    let draft = "unsaved 😀\nrecovered";
    let mut editor = EditorSession::new_empty(
        repository.clone(),
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state.clone(),
        documents.clone(),
    );
    editor
        .restore_snapshot(WorkspaceViewState {
            root: None,
            open_documents: vec![DocumentViewState {
                document_id: Some(DocumentId::new("previous-runtime-id")),
                path: path.clone(),
                draft_content: Some(draft.to_owned()),
                ..DocumentViewState::default()
            }],
            active_path: Some(path.clone()),
            active_document_id: None,
        })
        .unwrap();
    assert_eq!(editor.tabs().len(), 1);
    assert_eq!(editor.active_text().unwrap(), draft);
    assert!(editor.active_path().is_none());
    assert!(editor.is_dirty());
    assert!(editor.restore_warning().is_some());
    let recovered = documents
        .attach(editor.active_document_id().unwrap())
        .unwrap();
    assert_eq!(recovered.document.content_for_save(), draft);
    assert!(recovered.document.path().is_none());
    editor.update_active_view(0..0, 0, 0.0, 0.0);
    let persisted = state.load().unwrap().unwrap();
    assert_eq!(persisted.open_documents.len(), 1);
    assert!(persisted.open_documents[0].path.as_os_str().is_empty());
    assert_eq!(
        persisted.open_documents[0].draft_content.as_deref(),
        Some(draft)
    );
    assert!(repository.fingerprint(&path).unwrap().is_none());
    editor.restore_snapshot(persisted).unwrap();
    assert_eq!(editor.active_text().unwrap(), draft);
}

#[test]
fn restore_revision_conflict_preserves_both_concurrent_content_and_backup_draft() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("shared.md");
    insert_file(&repository, path.clone(), "saved");
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    *documents.concurrent_edit.lock().unwrap() = Some("newer remote draft".to_owned());
    let state = Arc::new(MemoryState::default());
    let mut editor = EditorSession::new_empty(
        repository.clone(),
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state.clone(),
        documents.clone(),
    );
    editor
        .restore_snapshot(WorkspaceViewState {
            root: None,
            open_documents: vec![DocumentViewState {
                document_id: Some(DocumentId::new("previous-runtime-id")),
                path: path.clone(),
                draft_content: Some("old backup 😀".to_owned()),
                ..DocumentViewState::default()
            }],
            active_path: Some(path.clone()),
            active_document_id: None,
        })
        .unwrap();
    assert_eq!(editor.tabs().len(), 2);
    assert_eq!(editor.active_text().unwrap(), "newer remote draft");
    let shared = documents.open(&path).unwrap();
    assert_eq!(shared.document.content_for_save(), "newer remote draft");
    let recovered = editor
        .tabs()
        .into_iter()
        .find(|tab| tab.path.is_none())
        .unwrap();
    assert_ne!(recovered.id, shared.id);
    assert!(editor.activate_document(&recovered.id));
    assert_eq!(editor.active_text().unwrap(), "old backup 😀");
    assert!(editor.is_dirty());
    assert!(editor.restore_warning().is_some());
    assert_eq!(
        documents
            .attach(&recovered.id)
            .unwrap()
            .document
            .content_for_save(),
        "old backup 😀"
    );
    let persisted = state.load().unwrap().unwrap();
    assert!(
        persisted
            .open_documents
            .iter()
            .any(|view| view.path.as_os_str().is_empty()
                && view.draft_content.as_deref() == Some("old backup 😀"))
    );
    editor.restore_snapshot(persisted).unwrap();
    assert!(editor.activate_document(&recovered.id));
    assert_eq!(editor.active_text().unwrap(), "old backup 😀");
    assert_eq!(
        documents
            .attach(&shared.id)
            .unwrap()
            .document
            .content_for_save(),
        "newer remote draft"
    );
    assert_eq!(repository.read_file(&path).unwrap().bytes, b"saved");
}
