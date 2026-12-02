use super::*;

#[test]
fn selected_document_identity_takes_precedence_with_legacy_path_fallback() {
    let repository = Arc::new(MemoryRepository::default());
    let first_path = PathBuf::from("first.txt");
    let second_path = PathBuf::from("second.txt");
    insert_file(&repository, first_path.clone(), "first");
    insert_file(&repository, second_path.clone(), "second");
    let mut editor = session(repository, Arc::new(MemoryState::default()));
    editor.open_path(first_path.clone()).unwrap();
    let first = editor.active_document_id().unwrap().clone();
    editor.open_path(second_path.clone()).unwrap();
    let mut snapshot = editor.snapshot();
    snapshot.active_document_id = Some(first.clone());
    editor.restore_snapshot(snapshot.clone()).unwrap();
    assert_eq!(editor.active_document_id(), Some(&first));
    assert_eq!(editor.active_path(), Some(first_path.as_path()));
    snapshot.active_document_id = None;
    editor.restore_snapshot(snapshot).unwrap();
    assert_eq!(editor.active_path(), Some(second_path.as_path()));
}
