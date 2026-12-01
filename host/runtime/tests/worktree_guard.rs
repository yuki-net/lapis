//! worktree 削除前の使用中チェック。未保存 Document・接続中 Session・外部資源を対象にする。

use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use backend_state::{
    BackendService, BackendState, EmbeddedClient, WorkspaceEntry, WorkspaceFileBackend,
    WorkspaceRegistration,
};
use client_api::{
    DocumentCloseRequest, DocumentDiscardRequest, DocumentEditRequest, DocumentOpenRequest,
    DocumentTextEdit, DocumentTransaction, RequestBody, ResponseBody, SessionId, WorkspaceId,
    WorkspaceRelativePath,
};
use document::{DocumentError, DocumentRepository, FileData, FileFingerprint};

/// 実ファイルを読む DocumentRepository。未保存 Document の判定だけに使う。
struct RealFiles;

fn fingerprint(path: &Path, bytes: &[u8]) -> Result<FileFingerprint, DocumentError> {
    let modified_nanos = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos());
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    Ok(FileFingerprint::new(
        bytes.len() as u64,
        modified_nanos,
        hasher.finish(),
    ))
}

impl DocumentRepository for RealFiles {
    fn read_file(&self, path: &Path) -> Result<FileData, DocumentError> {
        let bytes = fs::read(path).map_err(|error| DocumentError::io(error.to_string()))?;
        Ok(FileData {
            fingerprint: fingerprint(path, &bytes)?,
            bytes,
        })
    }

    fn write_file(
        &self,
        path: &Path,
        content: &[u8],
        _: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        fs::write(path, content).map_err(|error| DocumentError::io(error.to_string()))?;
        fingerprint(path, content)
    }

    fn fingerprint(&self, path: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        match fs::read(path) {
            Ok(bytes) => fingerprint(path, &bytes).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(DocumentError::io(error.to_string())),
        }
    }
}

impl WorkspaceFileBackend for RealFiles {
    fn create_directory(&self, path: &Path) -> Result<(), DocumentError> {
        fs::create_dir_all(path).map_err(|error| DocumentError::io(error.to_string()))
    }

    fn list_children(&self, _: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }
}

/// root とその下の wt を登録した service を作る。
fn workspace_pair() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    std::path::PathBuf,
    BackendState,
) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let worktree = root.join("wt");
    fs::create_dir_all(&worktree).unwrap();
    let state = BackendState::new([
        WorkspaceRegistration::new(
            WorkspaceId::try_new("root").unwrap(),
            "root",
            root.clone(),
            Arc::new(RealFiles),
        ),
        WorkspaceRegistration::new(
            WorkspaceId::try_new("worktree").unwrap(),
            "worktree",
            worktree.clone(),
            Arc::new(RealFiles),
        ),
    ])
    .unwrap();
    (directory, root, worktree, state)
}

#[test]
fn connected_session_blocks_worktree_removal_until_disconnect() {
    let (_directory, _root, worktree, state) = workspace_pair();
    let service = BackendService::start(state).unwrap();
    let worktree_id = WorkspaceId::try_new("worktree").unwrap();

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

/// worktree 内の path を開いたままの Document は、別 Workspace の Session からでも
/// 削除を止める。閉じれば予約できる。
/// worktree 内の path を開いたままの Document と、閉じた後も残る未保存の編集は、
/// 別 Workspace の Session からでも削除を止める。破棄すれば予約できる。
#[test]
fn unsaved_document_blocks_worktree_removal_until_discarded() {
    let (_directory, _root, worktree, state) = workspace_pair();
    fs::write(worktree.join("note.txt"), "note").unwrap();
    let service = BackendService::start(state).unwrap();
    let root_id = WorkspaceId::try_new("root").unwrap();
    let client = EmbeddedClient::connect(
        service.clone(),
        SessionId::try_new("session-root").unwrap(),
        root_id.clone(),
    )
    .unwrap();

    let open = || {
        let ResponseBody::DocumentOpen(opened) = client
            .request(RequestBody::DocumentOpen(DocumentOpenRequest {
                workspace_id: root_id.clone(),
                path: WorkspaceRelativePath::parse("wt/note.txt").unwrap(),
            }))
            .unwrap()
        else {
            panic!("expected opened document");
        };
        opened.document
    };
    let document = open();
    assert!(
        service.reserve_worktree_removal(worktree.clone()).is_err(),
        "開いている Document がある worktree は削除できない"
    );

    // 編集してから閉じる。attachment は外れても未保存の draft は残る。
    let transaction =
        DocumentTransaction::try_new(vec![DocumentTextEdit::try_new(0, 0, "x").unwrap()]).unwrap();
    let ResponseBody::DocumentEdit(edited) = client
        .request(RequestBody::DocumentEdit(DocumentEditRequest {
            document_id: document.document_id.clone(),
            base_revision: document.revision,
            transaction,
        }))
        .unwrap()
    else {
        panic!("expected edited document");
    };
    client
        .request(RequestBody::DocumentClose(DocumentCloseRequest {
            document_id: document.document_id.clone(),
        }))
        .unwrap();
    assert!(
        service.reserve_worktree_removal(worktree.clone()).is_err(),
        "未保存の Document がある worktree は削除できない"
    );

    // 開き直して draft を破棄し、閉じると予約できる。
    assert_eq!(open().revision, edited.revision);
    client
        .request(RequestBody::DocumentDiscard(DocumentDiscardRequest {
            document_id: document.document_id.clone(),
            base_revision: edited.revision,
        }))
        .unwrap();
    client
        .request(RequestBody::DocumentClose(DocumentCloseRequest {
            document_id: document.document_id,
        }))
        .unwrap();
    service
        .reserve_worktree_removal(worktree.clone())
        .expect("Document を破棄した後は予約できる");
    service.release_worktree_removal(&worktree);
}

/// 予約中の worktree は重ねて予約できない（親・子の path を含む）。
#[test]
fn reservation_blocks_overlapping_removals_until_released() {
    let (_directory, root, worktree, state) = workspace_pair();
    let service = BackendService::start(state).unwrap();

    service
        .reserve_worktree_removal(worktree.clone())
        .expect("使用中でなければ予約できる");
    assert!(
        service
            .reserve_worktree_removal(worktree.join("child"))
            .is_err(),
        "予約中 path の子は削除できない"
    );
    assert!(
        service.reserve_worktree_removal(root.clone()).is_err(),
        "予約中 path の親は削除できない"
    );

    service.release_worktree_removal(&worktree);
    service
        .reserve_worktree_removal(worktree.clone())
        .expect("解放後は予約できる");
    service.release_worktree_removal(&worktree);
}

/// 外部資源（拡張 PTY・Host Terminal）の登録 check が予約を止める。
#[test]
fn registered_resource_check_blocks_worktree_removal() {
    let (_directory, _root, worktree, state) = workspace_pair();
    let busy = Arc::new(AtomicBool::new(true));
    let observed = Arc::clone(&busy);
    state
        .resource_guard()
        .add_check(Arc::new(move |_| Ok(observed.load(Ordering::Acquire))))
        .unwrap();
    let service = BackendService::start(state).unwrap();

    assert!(
        service.reserve_worktree_removal(worktree.clone()).is_err(),
        "外部資源が動いている間は削除できない"
    );
    busy.store(false, Ordering::Release);
    service
        .reserve_worktree_removal(worktree.clone())
        .expect("外部資源が止まれば予約できる");
    service.release_worktree_removal(&worktree);
}
