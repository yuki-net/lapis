//! worktree 削除前の使用中チェック。未保存 Document と接続中 Session を対象にする。

use std::path::Path;
use std::sync::Arc;

use host_runtime::{
    BackendService, BackendState, EmbeddedClient, WorkspaceEntry, WorkspaceFileBackend,
    WorkspaceRegistration,
};
use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_wire::{SessionId, WorkspaceId};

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

/// `BackendHost::start` は PTY broker の `active_in` を削除ガードへ登録する
/// （host/app/src/lib.rs）。ここでは同じ配線（`ResourceGuard::add_check`）を
/// fake の使用中チェックで再現し、実行中のリソースがある間は削除を拒否し、
/// 解放後は削除できることを検証する (#491)。
///
/// チェック自体が失敗した場合も削除は拒否される（fail-closed）。
#[test]
fn registered_busy_check_blocks_worktree_removal_until_released() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let root = tempfile::tempdir().unwrap();
    let worktree = root.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    let root = root.path().canonicalize().unwrap();
    let worktree = worktree.canonicalize().unwrap();

    let root_id = WorkspaceId::try_new("root").unwrap();
    let state = BackendState::new([WorkspaceRegistration::new(
        root_id,
        "root",
        root,
        Arc::new(EmptyFiles),
    )])
    .unwrap();
    // PTY broker の `active_in` と同じく、その worktree で実行中のものがあるかを返す。
    let busy = Arc::new(AtomicBool::new(true));
    let observed = Arc::clone(&busy);
    state
        .resource_guard()
        .add_check(Arc::new(move |_root| Ok(observed.load(Ordering::Acquire))))
        .unwrap();
    let service = BackendService::start(state).unwrap();

    assert!(
        service.reserve_worktree_removal(worktree.clone()).is_err(),
        "実行中の PTY がある worktree は削除できない"
    );
    busy.store(false, Ordering::Release);
    service
        .reserve_worktree_removal(worktree.clone())
        .expect("PTY を解放すると削除を予約できる");
    service.release_worktree_removal(&worktree);
    service
        .reserve_worktree_removal(worktree.clone())
        .expect("取り消し後は再び予約できる");

    // 使用中チェックが失敗したら削除に倒す（fail-closed）。
    let state = BackendState::new([WorkspaceRegistration::new(
        WorkspaceId::try_new("broken").unwrap(),
        "broken",
        worktree.clone(),
        Arc::new(EmptyFiles),
    )])
    .unwrap();
    state
        .resource_guard()
        .add_check(Arc::new(|_root| Err("PTY service unavailable".into())))
        .unwrap();
    let service = BackendService::start(state).unwrap();
    assert!(
        service.reserve_worktree_removal(worktree).is_err(),
        "使用中チェックの失敗は削除の拒否として扱う"
    );
}
