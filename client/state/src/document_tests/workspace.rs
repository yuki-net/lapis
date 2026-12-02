use super::*;

#[test]
fn failed_workspace_restore_retains_saved_root_without_authorizing_operations() {
    struct UnavailableTree {
        fail: std::sync::atomic::AtomicBool,
    }
    impl WorkspaceRepository for UnavailableTree {
        fn create_directory(&self, _: &Path, _: &str) -> Result<(), WorkspaceError> {
            panic!("Unavailable Workspace must not receive filesystem operations")
        }
        fn list_tree(&self, _: &Path) -> Result<Vec<FileEntry>, WorkspaceError> {
            if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
                Err(WorkspaceError::new("tree temporarily unavailable"))
            } else {
                Ok(Vec::new())
            }
        }
    }
    for registration_fails in [true, false] {
        let files = Arc::new(MemoryRepository::default());
        let connection = Arc::new(MemoryDocuments::new(files));
        connection
            .workspace_failure
            .store(registration_fails, std::sync::atomic::Ordering::SeqCst);
        let repository = Arc::new(UnavailableTree {
            fail: std::sync::atomic::AtomicBool::new(!registration_fails),
        });
        let state = Arc::new(MemoryState::default());
        let mut editor = EditorSession::new_empty(
            repository.clone(),
            Arc::new(FixedDialog {
                workspace: None,
                save: None,
            }),
            state.clone(),
            connection.clone(),
        );
        let root = PathBuf::from("temporarily-offline");
        editor
            .restore_snapshot(WorkspaceViewState {
                root: Some(root.clone()),
                open_documents: vec![DocumentViewState {
                    draft_content: Some("recovered input".into()),
                    ..Default::default()
                }],
                ..Default::default()
            })
            .unwrap();
        assert!(editor.workspace_root().is_none());
        assert!(editor.workspace_id().is_none());
        assert!(editor.new_folder().is_err());
        assert!(editor.restore_warning().is_some());
        assert_eq!(editor.active_text().unwrap(), "recovered input");
        editor.persist().unwrap();
        let saved = state.load().unwrap().unwrap();
        assert_eq!(saved.root, Some(root.clone()));
        editor.restore_snapshot(saved.clone()).unwrap();
        assert_eq!(editor.snapshot().root, Some(root.clone()));
        connection
            .workspace_failure
            .store(false, std::sync::atomic::Ordering::SeqCst);
        repository
            .fail
            .store(false, std::sync::atomic::Ordering::SeqCst);
        editor.restore_snapshot(saved).unwrap();
        assert_eq!(editor.workspace_root(), Some(root.as_path()));
        let replacement = PathBuf::from("explicitly-opened");
        editor.open_workspace(replacement.clone()).unwrap();
        assert_eq!(state.load().unwrap().unwrap().root, Some(replacement));
        editor.close_workspace().unwrap();
        assert!(state.load().unwrap().unwrap().root.is_none());
        assert!(editor.snapshot().root.is_none());
    }
}

#[test]
fn explicit_workspace_close_clears_a_root_retained_after_restore_failure() {
    let repository = Arc::new(MemoryRepository::default());
    let connection = Arc::new(MemoryDocuments::new(repository.clone()));
    connection
        .workspace_failure
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let state = Arc::new(MemoryState::default());
    let mut editor = EditorSession::new_empty(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state.clone(),
        connection,
    );
    editor
        .restore_snapshot(WorkspaceViewState {
            root: Some(PathBuf::from("offline")),
            ..Default::default()
        })
        .unwrap();
    editor.persist().unwrap();
    assert!(state.load().unwrap().unwrap().root.is_some());
    editor.close_workspace().unwrap();
    assert!(state.load().unwrap().unwrap().root.is_none());
}
