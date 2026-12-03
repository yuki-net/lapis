use super::*;

#[test]
fn old_conversation_view_defaults_workbench_state() {
    let view: ConversationViewState = serde_json::from_str(r#"{"active_tool":"files"}"#).unwrap();
    assert_eq!(view.workbench, WorkbenchViewState::default());
}

#[test]
fn connected_workspace_name_comes_from_the_host_identity_without_switch_candidates() {
    let repository = Arc::new(IdentityRepository::with_identity(repo_identity(
        "repo", "checkout",
    )));
    let mut editor = identity_session(repository);
    // Remote の root は profile の label から作る仮想パスで、切替候補は空。
    let root = PathBuf::from("remote/snowfairy-checkout");

    editor.open_workspace(root).unwrap();

    assert_eq!(editor.workspace_name(), "repo");
    assert_eq!(
        workspace_label(
            Some(editor.workspace_name()),
            editor.workspace_id().map(WorkspaceId::as_str)
        ),
        "Workspace repo (test-workspace)"
    );
}

#[test]
fn identity_failure_does_not_replace_the_workspace_name_with_the_root_name() {
    let repository = Arc::new(IdentityRepository::with_identity(repo_identity(
        "repo", "checkout",
    )));
    repository.fail(true);
    let mut editor = identity_session(repository);

    editor
        .open_workspace(PathBuf::from("remote/snowfairy-checkout"))
        .unwrap();

    assert_eq!(editor.workspace_name(), "");
    assert_eq!(
        workspace_label(
            Some(editor.workspace_name()),
            editor.workspace_id().map(WorkspaceId::as_str)
        ),
        "Workspace test-workspace"
    );
}

#[test]
fn identity_failure_keeps_the_name_already_known_for_the_workspace() {
    let repository = Arc::new(IdentityRepository::with_identity(repo_identity(
        "repo", "checkout",
    )));
    let mut editor = identity_session(repository.clone());
    let root = PathBuf::from("remote/snowfairy-checkout");
    editor.open_workspace(root.clone()).unwrap();
    repository.fail(true);

    editor.open_workspace(root).unwrap();

    assert_eq!(editor.workspace_name(), "repo");
}
#[test]
fn new_empty_starts_without_workspace_or_document() {
    let repository = Arc::new(MemoryRepository::default());
    let editor = EditorSession::new_empty(
        repository.clone(),
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(MemoryState::default()),
        Arc::new(MemoryDocuments::new(repository)),
    );

    assert!(editor.workspace_root().is_none());
    assert!(editor.tabs().is_empty());
}

#[test]
fn opens_and_switches_three_documents() {
    let repository = Arc::new(MemoryRepository::default());
    let state = Arc::new(MemoryState::default());
    for name in ["one.rs", "two.md", "three.txt"] {
        insert_file(&repository, PathBuf::from(name), name);
    }
    let mut editor = session(repository, state);
    for name in ["one.rs", "two.md", "three.txt"] {
        editor.open_path(PathBuf::from(name)).unwrap();
    }
    assert!(editor.tabs().len() >= 3);
    let first = editor.tabs()[1].id.clone();
    assert!(editor.activate_document(&first));
    assert_eq!(editor.active_document_id(), Some(&first));
}

#[test]
fn closing_active_document_selects_the_previous_document() {
    let repository = Arc::new(MemoryRepository::default());
    let state = Arc::new(MemoryState::default());
    for name in ["one.rs", "two.md", "three.txt"] {
        insert_file(&repository, PathBuf::from(name), name);
    }
    let mut editor = session(repository, state);
    for name in ["one.rs", "two.md", "three.txt"] {
        editor.open_path(PathBuf::from(name)).unwrap();
    }
    let tabs = editor.tabs();
    let active = tabs.iter().find(|tab| tab.active).unwrap().id.clone();
    let previous = tabs[tabs.len() - 2].id.clone();

    assert!(
        editor
            .close_document(&active, DocumentCloseDisposition::PreserveChanges)
            .unwrap()
    );
    assert_eq!(editor.active_document_id(), Some(&previous));
}

#[test]
fn closing_inactive_document_keeps_the_active_document() {
    let repository = Arc::new(MemoryRepository::default());
    let state = Arc::new(MemoryState::default());
    for name in ["one.rs", "two.md", "three.txt"] {
        insert_file(&repository, PathBuf::from(name), name);
    }
    let mut editor = session(repository, state);
    for name in ["one.rs", "two.md", "three.txt"] {
        editor.open_path(PathBuf::from(name)).unwrap();
    }
    let tabs = editor.tabs();
    let inactive = tabs.iter().find(|tab| !tab.active).unwrap().id.clone();
    let active = tabs.iter().find(|tab| tab.active).unwrap().id.clone();
    assert_eq!(editor.active_document_id(), Some(&active));

    assert!(
        editor
            .close_document(&inactive, DocumentCloseDisposition::PreserveChanges)
            .unwrap()
    );
    assert_eq!(editor.active_document_id(), Some(&active));
}

#[test]
fn dirty_document_requires_disposition_before_close() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("note.md");
    insert_file(&repository, path.clone(), "base");
    let mut editor = session(repository, Arc::new(MemoryState::default()));
    editor.open_path(path).unwrap();
    let id = editor.active_document_id().unwrap().clone();
    editor.replace_range(0..4, "draft").unwrap();

    assert_eq!(
        editor
            .close_document(&id, DocumentCloseDisposition::PreserveChanges)
            .unwrap_err()
            .kind(),
        DocumentErrorKind::Conflict
    );
    assert!(
        editor
            .close_document(&id, DocumentCloseDisposition::DiscardChanges)
            .unwrap()
    );
    assert!(editor.tabs().iter().all(|tab| tab.id != id));
}

#[test]
fn cancelled_save_path_keeps_all_tabs_and_the_unsaved_input() {
    let mut editor = session(
        Arc::new(MemoryRepository::default()),
        Arc::new(MemoryState::default()),
    );
    let first = editor.active_document_id().unwrap().clone();
    editor.new_document();
    editor.replace_range(0..0, "keep draft").unwrap();
    let dirty = editor.active_document_id().unwrap().clone();
    assert_eq!(editor.save_document().unwrap(), DocumentAction::Cancelled);
    assert_eq!(editor.tabs().len(), 2);
    assert!(editor.tabs().iter().any(|tab| tab.id == first));
    assert!(editor.tabs().iter().any(|tab| tab.id == dirty && tab.dirty));
    assert_eq!(
        editor
            .document_connection()
            .attach(&dirty)
            .unwrap()
            .document
            .content_for_save(),
        "keep draft"
    );
}

#[test]
fn group_close_preflight_keeps_clean_tabs_when_another_tab_is_unapproved() {
    let repository = Arc::new(MemoryRepository::default());
    let mut editor = session(repository, Arc::new(MemoryState::default()));
    let clean = editor.active_document_id().unwrap().clone();
    let clean_revision = editor.active_revision();
    editor.new_document();
    editor.replace_range(0..0, "draft").unwrap();
    let dirty = editor.active_document_id().unwrap().clone();
    let dirty_revision = editor.active_revision();
    let plan = vec![
        (
            clean.clone(),
            DocumentCloseDisposition::PreserveChanges,
            clean_revision,
        ),
        (
            dirty.clone(),
            DocumentCloseDisposition::PreserveChanges,
            dirty_revision,
        ),
    ];
    assert!(editor.close_documents(&plan).is_err());
    assert!(editor.tabs().iter().any(|tab| tab.id == clean));
    assert!(editor.tabs().iter().any(|tab| tab.id == dirty && tab.dirty));
    editor
        .close_documents(&[
            (
                clean,
                DocumentCloseDisposition::PreserveChanges,
                clean_revision,
            ),
            (
                dirty,
                DocumentCloseDisposition::DiscardChanges,
                dirty_revision,
            ),
        ])
        .unwrap();
    assert!(editor.tabs().is_empty());
}

#[test]
fn group_close_rejects_changes_after_confirmation_without_closing_any_tab() {
    let repository = Arc::new(MemoryRepository::default());
    let mut editor = session(repository, Arc::new(MemoryState::default()));
    let first = editor.active_document_id().unwrap().clone();
    let first_revision = editor.active_revision();
    editor.new_document();
    let second = editor.active_document_id().unwrap().clone();
    let confirmed_revision = editor.active_revision();
    editor.replace_range(0..0, "new input").unwrap();
    assert!(
        editor
            .close_documents(&[
                (
                    first.clone(),
                    DocumentCloseDisposition::PreserveChanges,
                    first_revision
                ),
                (
                    second.clone(),
                    DocumentCloseDisposition::DiscardChanges,
                    confirmed_revision
                ),
            ])
            .is_err()
    );
    assert_eq!(editor.tabs().len(), 2);
    assert!(editor.tabs().iter().any(|tab| tab.id == first));
    assert!(
        editor
            .tabs()
            .iter()
            .any(|tab| tab.id == second && tab.dirty)
    );
}

#[test]
fn save_detects_external_conflict() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("note.md");
    insert_file(&repository, path.clone(), "old");
    let mut editor = session(repository.clone(), Arc::new(MemoryState::default()));
    editor.open_path(path.clone()).unwrap();
    editor.replace_range(0..3, "local").unwrap();
    insert_file(&repository, path, "external");

    let error = editor.save_document().unwrap_err();
    assert_eq!(error.kind(), DocumentErrorKind::Conflict);
}

#[test]
fn workspace_and_dirty_documents_restore() {
    let repository = Arc::new(MemoryRepository::default());
    let state = Arc::new(MemoryState::default());
    let root = PathBuf::from("repo");
    let path = root.join("note.md");
    insert_file(&repository, path.clone(), "base");
    {
        let mut editor = session(repository.clone(), state.clone());
        editor.open_workspace(root.clone()).unwrap();
        editor.open_path(path.clone()).unwrap();
        editor.replace_range(0..4, "draft😀").unwrap();
    }

    let restored = session(repository, state);
    assert_eq!(restored.workspace_root(), Some(root.as_path()));
    assert!(restored.is_dirty());
    assert_eq!(restored.slice_chars(0..6).unwrap(), "draft😀");
}

#[test]
fn conversations_switch_independent_workspace_snapshots() {
    let repository = Arc::new(MemoryRepository::default());
    let root = PathBuf::from("repo");
    let first_path = root.join("first.md");
    let second_path = root.join("second.md");
    insert_file(&repository, first_path.clone(), "first");
    insert_file(&repository, second_path.clone(), "second");
    let mut editor = session(repository, Arc::new(MemoryState::default()));
    editor.open_workspace(root).unwrap();
    editor.open_path(first_path).unwrap();

    let store = Arc::new(MemoryConversationState::default());
    let mut conversations = ConversationSession::new(store.clone(), editor.snapshot());
    let first = conversations.active_id().clone();
    conversations
        .capture(&mut editor, ConversationViewState::default(), &[])
        .unwrap();
    let second = conversations
        .create(
            &mut editor,
            ConversationViewState {
                show_panel_controls: false,
                ..ConversationViewState::default()
            },
        )
        .unwrap();
    editor.open_path(second_path).unwrap();
    conversations
        .capture(&mut editor, conversations.active_view(), &[])
        .unwrap();

    let first_view = conversations.switch(&first, &mut editor).unwrap();
    assert!(first_view.show_panel_controls);
    assert_eq!(editor.tabs().len(), 1);
    assert_eq!(editor.display_name(), "first.md");

    let second_view = conversations.switch(&second, &mut editor).unwrap();
    assert!(!second_view.show_panel_controls);
    assert_eq!(editor.tabs().len(), 2);
    assert_eq!(editor.display_name(), "second.md");

    let persisted = store.load().unwrap();
    assert_eq!(persisted.1.len(), 2);
    assert_eq!(persisted.2, Some(second));
}

#[test]
fn conversation_session_forwards_workspace_changes_to_the_repository() {
    let repository = Arc::new(MemoryRepository::default());
    let editor = session(repository, Arc::new(MemoryState::default()));
    let store = Arc::new(WorkspaceRecordingConversationState::default());
    let conversations = ConversationSession::new(store.clone(), editor.snapshot());

    let workspace = WorkspaceId::new("workspace-1");
    conversations.set_workspace(Some(&workspace));
    conversations.set_workspace(None);

    assert_eq!(
        store.workspaces.lock().unwrap().as_slice(),
        &[Some(workspace), None],
        "Session は受けた Workspace をそのまま Repository へ委譲する"
    );
}
