use app_persistence::{LocalConversationRepository, LocalWorkspaceStateRepository};
use client_state::{ConversationSession, EditorSession};
use host_app::BackendHost;
use std::sync::Arc;

use super::support::NoDialog;

#[test]
fn unchanged_window_adopts_latest_conversation_on_capture_and_switch_without_forking_or_overwriting()
 {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    std::fs::write(root.join("note.ts"), "base").unwrap();
    let host = BackendHost::start().unwrap();
    let make_editor = |name: &str| {
        let mut editor = EditorSession::new_empty(
            host.workspaces(),
            Arc::new(NoDialog),
            Arc::new(LocalWorkspaceStateRepository::new(root.join(name))),
            host.documents(),
        );
        editor.open_workspace(root.clone()).unwrap();
        editor
    };
    let mut first_editor = make_editor("first.json");
    let mut second_editor = make_editor("second.json");
    let repository = Arc::new(LocalConversationRepository::new(
        root.join("conversations.json"),
    ));
    let mut first = ConversationSession::new(repository.clone(), first_editor.snapshot());
    first
        .capture(&mut first_editor, Default::default(), &[])
        .unwrap();
    let mut second = ConversationSession::new(repository.clone(), second_editor.snapshot());
    let active = second.active_id().clone();
    first_editor.open_path(root.join("note.ts")).unwrap();
    first_editor.replace_range(0..4, "first draft").unwrap();
    first
        .capture(&mut first_editor, Default::default(), &[])
        .unwrap();
    second
        .capture(&mut second_editor, Default::default(), &[])
        .unwrap();
    assert_eq!(second.records().len(), 1);
    assert_eq!(second.active_id(), &active);
    assert_eq!(second_editor.active_text().unwrap(), "first draft");
    // 最新状態の採用後、次のcaptureで古いEditor状態を書き戻さない。
    second
        .capture(&mut second_editor, Default::default(), &[])
        .unwrap();
    first_editor.new_document();
    first_editor.replace_range(0..0, "new draft").unwrap();
    first
        .capture(&mut first_editor, Default::default(), &[])
        .unwrap();
    second.switch(&active, &mut second_editor).unwrap();
    assert_eq!(second.records().len(), 1);
    assert_eq!(second_editor.active_text().unwrap(), "new draft");
    second
        .capture(&mut second_editor, Default::default(), &[])
        .unwrap();
    let reloaded = ConversationSession::new(repository, Default::default());
    assert_eq!(reloaded.records().len(), 1);
    assert_eq!(
        reloaded.active_record().unwrap().workspace,
        second_editor.snapshot()
    );
}

#[test]
fn concurrent_conversation_saves_preserve_both_drafts_and_allow_further_saves() {
    use client_state::{ConversationViewState, ViewBindingState, ViewScopeState};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    for name in ["a.ts", "b.ts"] {
        std::fs::write(root.join(name), "base").unwrap();
    }
    let host = BackendHost::start().unwrap();
    let make_editor = |name: &str| {
        let mut editor = EditorSession::new_empty(
            host.workspaces(),
            Arc::new(NoDialog),
            Arc::new(LocalWorkspaceStateRepository::new(root.join(name))),
            host.documents(),
        );
        editor.open_workspace(root.clone()).unwrap();
        editor
    };
    let mut first_editor = make_editor("first-editor.json");
    let mut second_editor = make_editor("second-editor.json");
    let repository = Arc::new(LocalConversationRepository::new(
        root.join("conversations.json"),
    ));
    let mut first = ConversationSession::new(repository.clone(), first_editor.snapshot());
    first
        .capture(&mut first_editor, Default::default(), &[])
        .unwrap();
    let mut second = ConversationSession::new(repository.clone(), second_editor.snapshot());
    first_editor.open_path(root.join("a.ts")).unwrap();
    first_editor.replace_range(0..4, "first draft").unwrap();
    second_editor.open_path(root.join("b.ts")).unwrap();
    second_editor.replace_range(0..4, "second draft").unwrap();
    first
        .capture(&mut first_editor, Default::default(), &[])
        .unwrap();
    let original_id = second.active_id().clone();
    let mut local_view = ConversationViewState::default();
    local_view.workbench.bindings.push(ViewBindingState {
        view: "terminal:terminal-1".into(),
        scope: ViewScopeState::Resource("terminal-1".into()),
    });
    second.capture(&mut second_editor, local_view, &[]).unwrap();
    assert_ne!(first.active_id(), second.active_id());
    assert!(
        second
            .active_record()
            .unwrap()
            .title
            .contains("競合から復旧")
    );
    let recovered_view = &second.active_record().unwrap().view.workbench;
    assert_eq!(
        recovered_view.bindings[0].scope,
        ViewScopeState::Resource("terminal-1".into())
    );
    assert_ne!(second.active_id(), &original_id);
    let count = second.records().len();
    second
        .capture(&mut second_editor, Default::default(), &[])
        .unwrap();
    assert_eq!(second.records().len(), count);
    let reloaded = ConversationSession::new(repository, Default::default());
    assert!(reloaded.load_error().is_none());
    let drafts: Vec<_> = reloaded
        .records()
        .iter()
        .flat_map(|record| record.workspace.open_documents.iter())
        .filter_map(|document| document.draft_content.as_deref())
        .collect();
    assert!(drafts.contains(&"first draft"));
    assert!(drafts.contains(&"second draft"));
    let first_root = root.join("first-project");
    let second_root = root.join("second-project");
    std::fs::create_dir(&first_root).unwrap();
    std::fs::create_dir(&second_root).unwrap();
    let first_project = first
        .register_project(&mut first_editor, first_root.clone())
        .unwrap();
    let second_project = second
        .register_project(&mut second_editor, second_root.clone())
        .unwrap();
    assert_ne!(first_project, second_project);
    second
        .create_conversation(&mut second_editor, &second_project, second_root, None)
        .unwrap();
    assert!(
        second
            .projects()
            .iter()
            .any(|project| project.root() == first_root)
    );
}

#[test]
fn independently_created_conversations_do_not_reuse_local_sequence_ids() {
    let directory = tempfile::tempdir().unwrap();
    let first = ConversationSession::new(
        Arc::new(LocalConversationRepository::new(
            directory.path().join("first.json"),
        )),
        Default::default(),
    );
    let second = ConversationSession::new(
        Arc::new(LocalConversationRepository::new(
            directory.path().join("second.json"),
        )),
        Default::default(),
    );
    assert!(first.load_error().is_none());
    assert!(second.load_error().is_none());
    assert_ne!(first.active_id(), second.active_id());
}

#[test]
fn independently_started_clients_keep_both_initial_conversations_when_saving() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let host = BackendHost::start().unwrap();
    let make_editor = |name: &str| {
        let mut editor = EditorSession::new_empty(
            host.workspaces(),
            Arc::new(NoDialog),
            Arc::new(LocalWorkspaceStateRepository::new(root.join(name))),
            host.documents(),
        );
        editor.open_workspace(root.clone()).unwrap();
        editor
    };
    let mut first_editor = make_editor("first.json");
    let mut second_editor = make_editor("second.json");
    let repository = Arc::new(LocalConversationRepository::new(
        root.join("conversations.json"),
    ));
    let mut first = ConversationSession::new(repository.clone(), first_editor.snapshot());
    let mut second = ConversationSession::new(repository.clone(), second_editor.snapshot());
    let first_id = first.active_id().clone();
    let second_id = second.active_id().clone();
    assert_ne!(first_id, second_id);
    first
        .capture(&mut first_editor, Default::default(), &[])
        .unwrap();
    second
        .capture(&mut second_editor, Default::default(), &[])
        .unwrap();
    let restored = ConversationSession::new(repository, Default::default());
    assert!(restored.load_error().is_none());
    assert!(
        restored
            .records()
            .iter()
            .any(|record| record.id == first_id)
    );
    assert!(
        restored
            .records()
            .iter()
            .any(|record| record.id == second_id)
    );
    assert_eq!(restored.active_id(), &second_id);
}

#[test]
fn existing_sequential_conversation_id_is_preserved_when_reopened() {
    use client_state::ConversationRepository;
    use protocol_types::editor_core::ConversationId;

    let directory = tempfile::tempdir().unwrap();
    let repository = Arc::new(LocalConversationRepository::new(
        directory.path().join("conversations.json"),
    ));
    let initial = ConversationSession::new(repository.clone(), Default::default());
    let mut records = initial.records().to_vec();
    let old_id = ConversationId::new("conversation-1");
    records[0].id = old_id.clone();
    repository
        .save(&Default::default(), &[], &records, &old_id)
        .unwrap();

    let restored = ConversationSession::new(repository, Default::default());
    assert!(restored.load_error().is_none());
    assert_eq!(restored.active_id(), &old_id);
}

#[test]
fn concurrent_removal_does_not_persist_a_missing_active_conversation() {
    use client_state::ConversationRepository;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let host = BackendHost::start().unwrap();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(root.join("editor.json"))),
        host.documents(),
    );
    editor.open_workspace(root.clone()).unwrap();
    let repository = Arc::new(LocalConversationRepository::new(
        root.join("conversations.json"),
    ));
    let mut first = ConversationSession::new(repository.clone(), editor.snapshot());
    first.capture(&mut editor, Default::default(), &[]).unwrap();
    let retained = first.active_id().clone();
    let removed = first.create(&mut editor, Default::default()).unwrap();
    let mut stale = ConversationSession::new(repository.clone(), editor.snapshot());

    let expected = repository.load().unwrap();
    let records: Vec<_> = expected
        .1
        .iter()
        .filter(|record| record.id != removed)
        .cloned()
        .collect();
    repository
        .save(&expected, &expected.0, &records, &retained)
        .unwrap();

    let project_root = root.join("another-project");
    std::fs::create_dir(&project_root).unwrap();
    stale.register_project(&mut editor, project_root).unwrap();
    assert_eq!(stale.active_id(), &retained);
    let stored = repository.load().unwrap();
    assert_eq!(stored.2.as_ref(), Some(&retained));
    assert!(
        stored
            .1
            .iter()
            .any(|record| Some(&record.id) == stored.2.as_ref())
    );
}

#[test]
fn closing_workspace_uses_a_scratch_record_and_keeps_the_conversation_draft() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    std::fs::write(root.join("note.ts"), "base").unwrap();
    let host = BackendHost::start().unwrap();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(root.join("editor.json"))),
        host.documents(),
    );
    editor.open_workspace(root.clone()).unwrap();
    let repository = Arc::new(LocalConversationRepository::new(
        root.join("conversations.json"),
    ));
    let mut tasks = ConversationSession::new(repository.clone(), editor.snapshot());
    editor.open_path(root.join("note.ts")).unwrap();
    editor.replace_range(0..4, "draft").unwrap();
    tasks.capture(&mut editor, Default::default(), &[]).unwrap();
    let original = tasks.active_id().clone();
    tasks.close_workspace(&mut editor).unwrap();
    assert!(editor.workspace_root().is_none());
    assert!(tasks.active_record().unwrap().sub_root.is_none());
    tasks.capture(&mut editor, Default::default(), &[]).unwrap();
    tasks.switch(&original, &mut editor).unwrap();
    assert_eq!(editor.active_text().unwrap(), "draft");
    assert!(
        ConversationSession::new(repository, Default::default())
            .load_error()
            .is_none()
    );
}

#[test]
fn reopening_project_restores_inactive_conversation_without_creating_duplicates() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(root.join("note.ts"), "original").unwrap();
    let host = BackendHost::start().unwrap();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(root.join("editor.txt"))),
        host.documents(),
    );
    editor.open_workspace(root.clone()).unwrap();
    let mut tasks = ConversationSession::new(
        Arc::new(LocalConversationRepository::new(
            root.join("conversations.json"),
        )),
        editor.snapshot(),
    );
    let first = tasks.active_id().clone();
    let project = tasks.projects()[0].id().clone();
    editor.open_path(root.join("note.ts")).unwrap();
    editor.replace_range(0..8, "draft").unwrap();
    tasks.capture(&mut editor, Default::default(), &[]).unwrap();
    tasks.open_project(&mut editor, other).unwrap();
    let count = tasks.records().len();
    tasks.open_project(&mut editor, root.clone()).unwrap();
    assert_eq!(tasks.active_id(), &first);
    assert_eq!(tasks.records().len(), count);
    assert_eq!(editor.active_text().unwrap(), "draft");
    tasks
        .create_conversation(&mut editor, &project, root.clone(), None)
        .unwrap();
    let active = tasks.active_id().clone();
    let before = editor.snapshot();
    assert!(tasks.open_project(&mut editor, root).is_err());
    assert_eq!(tasks.active_id(), &active);
    assert_eq!(tasks.records().len(), count + 1);
    assert_eq!(editor.snapshot(), before);
}
