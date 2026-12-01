//! worktree 削除前の使用中チェック。未保存 Document と接続中 Session を対象にする。

use std::path::Path;
use std::sync::Arc;

use backend_state::{
    BackendService, BackendState, EmbeddedClient, WorkspaceEntry, WorkspaceFileBackend,
    WorkspaceRegistration,
};
use client_api::{SessionId, WorkspaceId};
use document::{DocumentError, DocumentRepository, FileData, FileFingerprint};

struct EmptyFiles;

impl DocumentRepository for EmptyFiles {
    fn read_file(&self, _: &Path) -> Result<FileData, DocumentError> {
        Err(DocumentError::io("files are not used by this test"))
    }

    fn write_file(
        &self,
        _: &Path,
        _: &[u8],
        _: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        Err(DocumentError::io("files are not used by this test"))
    }

    fn fingerprint(&self, _: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(None)
    }
}

impl WorkspaceFileBackend for EmptyFiles {
    fn create_directory(&self, _: &Path) -> Result<(), DocumentError> {
        Ok(())
    }

    fn list_children(&self, _: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }
}

#[test]
fn connected_session_blocks_worktree_removal_until_disconnect() {
    let root = tempfile::tempdir().unwrap();
    let worktree = root.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    let root = root.path().canonicalize().unwrap();
    let worktree = worktree.canonicalize().unwrap();

    let root_id = WorkspaceId::try_new("root").unwrap();
    let worktree_id = WorkspaceId::try_new("worktree").unwrap();
    let state = BackendState::new([
        WorkspaceRegistration::new(root_id, "root", root.clone(), Arc::new(EmptyFiles)),
        WorkspaceRegistration::new(
            worktree_id.clone(),
            "worktree",
            worktree.clone(),
            Arc::new(EmptyFiles),
        ),
    ])
    .unwrap();
    let service = BackendService::start(state).unwrap();

    {
        let _client = EmbeddedClient::connect(
            service.clone(),
            SessionId::try_new("session-1").unwrap(),
            worktree_id,
        )
        .unwrap();
        assert!(
            service.reserve_worktree_removal(worktree.clone()).is_err(),
            "接続中の worktree は削除できない"
        );
    }

    service
        .reserve_worktree_removal(worktree.clone())
        .expect("切断後は削除を予約できる");
    service.release_worktree_removal(&worktree);
    service
        .reserve_worktree_removal(worktree)
        .expect("解放後は再び予約できる");
}
