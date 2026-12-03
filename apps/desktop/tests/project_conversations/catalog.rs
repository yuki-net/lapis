use app_persistence::{LocalConversationRepository, LocalWorkspaceStateRepository};
use client_state::{ConversationSession, EditorSession};
use host_app::BackendHost;
use std::sync::Arc;

use super::support::NoDialog;

#[test]
fn corrupt_catalog_is_reported_and_never_overwritten() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("conversations.json");
    std::fs::write(&path, "{broken").unwrap();
    let host = BackendHost::start().unwrap();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(
            directory.path().join("editor.txt"),
        )),
        host.documents(),
    );
    editor
        .open_workspace(directory.path().canonicalize().unwrap())
        .unwrap();
    let mut tasks = ConversationSession::new(
        Arc::new(LocalConversationRepository::new(path.clone())),
        editor.snapshot(),
    );
    assert!(tasks.load_error().is_some());
    assert!(tasks.capture(&mut editor, Default::default(), &[]).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "{broken");
}

#[test]
fn failed_conversation_persistence_restores_the_previous_editor_and_record() {
    let directory = tempfile::tempdir().unwrap();
    let primary = directory.path().join("primary");
    std::fs::create_dir(&primary).unwrap();
    let primary = primary.canonicalize().unwrap();
    std::fs::write(primary.join("note.ts"), "original").unwrap();
    let host = BackendHost::start().unwrap();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(
            directory.path().join("editor.txt"),
        )),
        host.documents(),
    );
    editor.open_workspace(primary.clone()).unwrap();
    editor.open_path(primary.join("note.ts")).unwrap();
    editor.replace_range(0..8, "unsaved draft").unwrap();
    let blocked = directory.path().join("blocked");
    let mut tasks = ConversationSession::new(
        Arc::new(LocalConversationRepository::new(
            blocked.join("conversations.json"),
        )),
        editor.snapshot(),
    );
    let active = tasks.active_id().clone();
    let project = tasks.projects()[0].id().clone();
    let document = editor.active_document_id().cloned();
    std::fs::write(blocked, "not a directory").unwrap();
    assert!(
        tasks
            .create_conversation(&mut editor, &project, primary, None)
            .is_err()
    );
    assert_eq!(tasks.active_id(), &active);
    assert_eq!(tasks.records().len(), 1);
    assert_eq!(editor.active_document_id(), document.as_ref());
    assert_eq!(editor.active_text().unwrap(), "unsaved draft");
}
