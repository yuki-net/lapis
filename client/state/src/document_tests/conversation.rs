use super::*;

#[test]
fn conversation_ids_are_unique_across_independent_window_sessions() {
    let store = Arc::new(MemoryConversationState::default());
    let mut first = ConversationSession::new(store.clone(), Default::default());
    let mut second = ConversationSession::new(store, Default::default());
    let mut ids = std::collections::HashSet::new();
    for _ in 0..32 {
        let mut editor = session(
            Arc::new(MemoryRepository::default()),
            Arc::new(MemoryState::default()),
        );
        assert!(ids.insert(first.create(&mut editor, Default::default()).unwrap()));
        let mut editor = session(
            Arc::new(MemoryRepository::default()),
            Arc::new(MemoryState::default()),
        );
        assert!(ids.insert(second.create(&mut editor, Default::default()).unwrap()));
    }
    assert_eq!(ids.len(), 64);
}

#[test]
fn untitled_selection_survives_conversation_switching() {
    let repository = Arc::new(MemoryRepository::default());
    let path = PathBuf::from("original.txt");
    insert_file(&repository, path.clone(), "saved");
    let mut editor = session(repository, Arc::new(MemoryState::default()));
    editor.open_path(path).unwrap();
    editor.recover_draft("selected recovery").unwrap();
    let selected = editor.active_document_id().unwrap().clone();
    let mut conversations = ConversationSession::new(
        Arc::new(MemoryConversationState::default()),
        editor.snapshot(),
    );
    let first = conversations.active_id().clone();
    conversations
        .capture(&mut editor, ConversationViewState::default(), &[])
        .unwrap();
    conversations
        .create(&mut editor, ConversationViewState::default())
        .unwrap();
    editor.new_document();
    conversations
        .capture(&mut editor, ConversationViewState::default(), &[])
        .unwrap();
    conversations.switch(&first, &mut editor).unwrap();
    assert_eq!(editor.active_document_id(), Some(&selected));
    assert_eq!(editor.active_text().unwrap(), "selected recovery");
}
