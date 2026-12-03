use app_persistence::{LocalConversationRepository, LocalWorkspaceStateRepository};
use client_state::{ConversationSession, EditorSession, SourceRole};
use client_terminal_state::TerminalSession;
use std::sync::Arc;

use super::support::{NoDialog, terminal_test_backend, terminal_test_host};

#[test]
fn resolving_selected_conversation_keeps_dirty_editor_and_running_terminal_context() {
    use client_state::ConversationViewState;

    let directory = tempfile::tempdir().unwrap();
    let primary = directory.path().join("a");
    let other = directory.path().join("b");
    std::fs::create_dir(&primary).unwrap();
    std::fs::create_dir(&other).unwrap();
    let primary = primary.canonicalize().unwrap();
    let other = other.canonicalize().unwrap();
    std::fs::write(primary.join("note.ts"), "base").unwrap();
    let (_state, host) = terminal_test_host();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(
            directory.path().join("editor.json"),
        )),
        host.documents(),
    );
    editor.open_workspace(primary.clone()).unwrap();
    let repository = Arc::new(LocalConversationRepository::new(
        directory.path().join("conversations.json"),
    ));
    let mut tasks = ConversationSession::new(repository.clone(), editor.snapshot());
    let a = tasks.active_id().clone();
    let project = tasks.projects()[0].id().clone();
    tasks
        .register_source(&mut editor, &project, other.clone())
        .unwrap();
    let b = tasks
        .create_conversation(&mut editor, &project, other.clone(), None)
        .unwrap();
    tasks.switch(&a, &mut editor).unwrap();
    editor.open_path(primary.join("note.ts")).unwrap();
    editor.replace_range(0..4, "dirty conversation a").unwrap();
    let before = editor.snapshot();
    let tabs = editor.tabs();
    let workspace = editor.workspace_id().cloned();
    let mut terminals = TerminalSession::new(terminal_test_backend(&host));
    let terminal = terminals.start(&primary, 80, 24).unwrap();
    let expected = host.documents().workspace(&other).unwrap();
    for selected in [&b, &a, &b, &a] {
        let record = tasks
            .records()
            .iter()
            .find(|record| &record.id == selected)
            .unwrap();
        let resolved = record
            .workspace
            .root
            .as_ref()
            .map(|root| host.documents().workspace(root).unwrap());
        if selected == &b {
            assert_eq!(resolved, Some(expected.clone()));
        }
        tasks
            .capture(
                &mut editor,
                ConversationViewState::default(),
                terminals.terminals(),
            )
            .unwrap();
        assert_eq!(tasks.active_id(), &a);
        assert_eq!(editor.snapshot(), before);
        assert_eq!(editor.tabs(), tabs);
        assert_eq!(editor.workspace_id(), workspace.as_ref());
        assert_eq!(terminals.terminals()[0].id, terminal);
        assert_eq!(terminals.terminals()[0].cwd, primary);
    }
    tasks
        .capture_with_terminals(&mut editor, tasks.active_view().clone(), None)
        .unwrap();
    assert_eq!(tasks.active_record().unwrap().terminals.len(), 1);
    assert_eq!(
        tasks.active_record().unwrap().terminals[0].id.as_ref(),
        Some(&terminal)
    );
    let terminal_b = terminals.start(&other, 80, 24).unwrap();
    let bound = client_terminal_state::RestoredTerminal {
        id: Some(terminal_b.clone()),
        cwd: other.clone(),
        status: protocol_types::terminal::TerminalStatus::Running,
        columns: 80,
        rows: 24,
    };
    tasks
        .capture_bound(
            &mut editor,
            tasks.active_view().clone(),
            Some(&b),
            Some(&[bound]),
        )
        .unwrap();
    assert_eq!(tasks.active_id(), &a);
    assert_eq!(editor.snapshot(), before);
    assert_eq!(
        tasks.active_record().unwrap().terminals[0].id.as_ref(),
        Some(&terminal)
    );
    assert_eq!(
        tasks
            .records()
            .iter()
            .find(|record| record.id == b)
            .unwrap()
            .terminals[0]
            .id
            .as_ref(),
        Some(&terminal_b)
    );
    let reloaded = ConversationSession::new(repository, Default::default());
    assert_eq!(reloaded.active_id(), &a);
    assert_eq!(
        std::fs::read_to_string(primary.join("note.ts")).unwrap(),
        "base"
    );
    // CI の失敗経路でも両方の子プロセスを回収し、後続テストへ停止を持ち越さない。
    let cleanup = [
        terminals.terminate(&terminal),
        terminals.terminate(&terminal_b),
    ];
    if let Some(error) = cleanup.into_iter().find_map(Result::err) {
        panic!("terminal cleanup failed: {error}");
    }
}

#[test]
fn project_conversations_restore_primary_sub_drafts_and_keep_host_terminal_running() {
    let (_state, host) = terminal_test_host();
    let directory = tempfile::tempdir().unwrap();
    let primary = directory.path().join("primary");
    let sub = directory.path().join("sub");
    std::fs::create_dir(&primary).unwrap();
    std::fs::create_dir(&sub).unwrap();
    let primary = primary.canonicalize().unwrap();
    let sub = sub.canonicalize().unwrap();
    std::fs::write(primary.join("note.ts"), "primary").unwrap();
    std::fs::write(sub.join("note.ts"), "sub").unwrap();
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(
            directory.path().join("editor.txt"),
        )),
        host.documents(),
    );
    editor.open_workspace(primary.clone()).unwrap();
    let repository = Arc::new(LocalConversationRepository::new(
        directory.path().join("conversations.json"),
    ));
    let mut tasks = ConversationSession::new(repository.clone(), editor.snapshot());
    let project = tasks.projects()[0].id().clone();
    tasks
        .register_source(&mut editor, &project, sub.clone())
        .unwrap();
    tasks
        .register_source(&mut editor, &project, primary.join("."))
        .unwrap();
    assert_eq!(tasks.projects()[0].sources().count(), 2);
    assert!(
        tasks
            .create_conversation(&mut editor, &project, directory.path().to_owned(), None)
            .is_err()
    );
    assert_eq!(editor.workspace_root(), Some(primary.as_path()));
    let first = tasks
        .create_conversation(&mut editor, &project, primary.clone(), Some(sub.clone()))
        .unwrap();
    editor.open_path(primary.join("note.ts")).unwrap();
    editor.replace_range(0..7, "primary draft").unwrap();
    let primary_document = editor.active_document_id().cloned();
    let mut terminal = TerminalSession::new(terminal_test_backend(&host));
    let terminal_id = terminal.start(&primary, 80, 24).unwrap();
    tasks
        .capture(&mut editor, Default::default(), terminal.terminals())
        .unwrap();
    tasks.switch_source(&mut editor, SourceRole::Sub).unwrap();
    assert_eq!(editor.workspace_root(), Some(sub.as_path()));
    assert!(tasks.active_record().unwrap().terminals.is_empty());
    editor.open_path(sub.join("note.ts")).unwrap();
    editor.replace_range(0..3, "sub draft").unwrap();
    tasks.capture(&mut editor, Default::default(), &[]).unwrap();
    let second = tasks
        .create_conversation(&mut editor, &project, primary.clone(), None)
        .unwrap();
    assert_ne!(first, second);
    assert!(editor.tabs().is_empty());
    tasks.switch(&first, &mut editor).unwrap();
    assert_eq!(editor.active_text().unwrap(), "sub draft");
    tasks
        .switch_source(&mut editor, SourceRole::Primary)
        .unwrap();
    assert_eq!(editor.active_document_id(), primary_document.as_ref());
    assert_eq!(editor.active_text().unwrap(), "primary draft");
    assert_eq!(tasks.active_record().unwrap().terminals.len(), 1);
    assert_eq!(tasks.active_record().unwrap().terminals[0].cwd, primary);
    terminal
        .input(
            &terminal_id,
            if cfg!(windows) {
                "Write-Output ('TASK_' + 'ALIVE')\r"
            } else {
                "printf 'TASK_%s\\n' ALIVE\r"
            },
        )
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        terminal.refresh().unwrap();
        if terminal.terminals()[0]
            .screen
            .plain_text()
            .contains("TASK_ALIVE")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "会話切替後のPTYが入力に応答しません"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(primary.join("note.ts")).unwrap(),
        "primary"
    );
    assert_eq!(std::fs::read_to_string(sub.join("note.ts")).unwrap(), "sub");
    let reloaded = ConversationSession::new(repository, Default::default());
    assert_eq!(reloaded.active_id(), &first);
    assert_eq!(reloaded.projects()[0].sources().count(), 2);
    reloaded.restore_active(&mut editor).unwrap();
    assert_eq!(editor.active_text().unwrap(), "primary draft");
    terminal.terminate(&terminal_id).unwrap();
}
