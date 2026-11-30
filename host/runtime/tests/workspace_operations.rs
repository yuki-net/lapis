//! git wire 操作が拡張ディスパッチへ翻訳されることの検証 (#446 part 2)。
//!
//! Host は git を実行しないため、テストでも実 git の代わりに
//! `GitOperationExecutor` の fake が `git.v1.*` 呼び出しを記録・応答する。

use backend_state::{
    BackendService, BackendState, BackendStateError, EmbeddedClient, GitDispatchContext,
    GitOperationExecutor, WorkspaceEntry, WorkspaceFileBackend, WorkspaceRegistration,
};
use client_api::git;
use client_api::git::{TaskWorktree, WorktreeState};
use client_api::{
    RequestBody, ResponseBody, SessionId, WorkspaceId, WorkspaceOperation as Operation,
    WorkspaceOperationRequest, WorkspaceOperationResponse as Outcome, WorkspaceRelativePath,
};
use document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use editor_core::TaskId;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

struct EmptyFiles;
impl DocumentRepository for EmptyFiles {
    fn read_file(&self, _: &Path) -> Result<FileData, DocumentError> {
        Err(DocumentError::io("未使用"))
    }
    fn write_file(
        &self,
        _: &Path,
        _: &[u8],
        _: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        Err(DocumentError::io("未使用"))
    }
    fn fingerprint(&self, _: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(None)
    }
}
impl WorkspaceFileBackend for EmptyFiles {
    fn create_directory(&self, _: &std::path::Path) -> Result<(), document::DocumentError> {
        Err(document::DocumentError::io("Unsupported"))
    }
    fn list_children(&self, _: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(vec![])
    }
}

/// git 拡張のふりをする fake。呼び出しを記録し、決まった JSON を返す。
#[derive(Default)]
struct FakeGitExecutor {
    /// (operation, payload) の記録。
    calls: Mutex<Vec<(String, serde_json::Value)>>,
    trees: Mutex<Vec<TaskWorktree>>,
    status_files: Mutex<Vec<git::GitFileSnapshot>>,
    status_repository_root_outside: Mutex<bool>,
    blocked_status: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    blocked_discard: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    fail_worktree_lookup: Mutex<bool>,
}

impl FakeGitExecutor {
    fn snapshot(&self, workspace: &str, worktree: Option<&TaskId>) -> git::GitSnapshot {
        git::GitSnapshot {
            workspace_id: editor_core::WorkspaceId::new(workspace),
            worktree_id: worktree.cloned(),
            revision: 1,
            branch: "test".into(),
            head: "abc".into(),
            files: self.status_files.lock().unwrap().clone(),
        }
    }

    fn outside_root(&self, root: &Path) -> PathBuf {
        if *self.status_repository_root_outside.lock().unwrap() {
            root.parent().unwrap().to_owned()
        } else {
            root.to_owned()
        }
    }

    fn tree_for(&self, id: &TaskId) -> Result<TaskWorktree, BackendStateError> {
        if *self.fail_worktree_lookup.lock().unwrap() {
            return Err(BackendStateError::Operation(
                "Git repository not found".into(),
            ));
        }
        self.trees
            .lock()
            .unwrap()
            .iter()
            .find(|tree| &tree.task_id == id)
            .cloned()
            .ok_or(BackendStateError::WorkspaceDenied)
    }
}

impl GitOperationExecutor for FakeGitExecutor {
    fn dispatch(
        &self,
        _context: &GitDispatchContext,
        operation: &str,
        payload: serde_json::Value,
    ) -> Result<serde_json::Value, BackendStateError> {
        self.calls
            .lock()
            .unwrap()
            .push((operation.to_owned(), payload.clone()));
        let root = Path::new(
            payload["root"]
                .as_str()
                .ok_or(BackendStateError::WorkspaceDenied)?,
        );
        match operation {
            "git.v1.repositories" => Ok(serde_json::json!({
                "repositories": [{ "id": "root", "path": null }]
            })),
            "git.v1.status" => {
                let blocked = self.blocked_status.lock().unwrap().take();
                if let Some((entered, release)) = blocked {
                    entered.send(()).unwrap();
                    release.recv().unwrap();
                }
                let worktree = payload
                    .get("worktree_id")
                    .and_then(|value| value.as_str())
                    .map(TaskId::new);
                let directory = Path::new(
                    payload["directory"]
                        .as_str()
                        .ok_or(BackendStateError::WorkspaceDenied)?,
                );
                let workspace = payload["workspace_id"]
                    .as_str()
                    .ok_or(BackendStateError::WorkspaceDenied)?;
                Ok(serde_json::json!({
                    "snapshot": self.snapshot(workspace, worktree.as_ref()),
                    "repository_root": self.outside_root(directory).to_string_lossy(),
                }))
            }
            "git.v1.diff" => {
                let directory = Path::new(
                    payload["directory"]
                        .as_str()
                        .ok_or(BackendStateError::WorkspaceDenied)?,
                );
                Ok(serde_json::json!({
                    "diff": {
                        "path": payload["path"],
                        "additions": 1,
                        "deletions": 0,
                        "patch": "+test",
                        "binary": false,
                    },
                    "repository_root": self.outside_root(directory).to_string_lossy(),
                }))
            }
            "git.v1.action" => {
                let directory = Path::new(
                    payload["directory"]
                        .as_str()
                        .ok_or(BackendStateError::WorkspaceDenied)?,
                );
                Ok(serde_json::json!({
                    "result": git::GitActionResult {
                        diff: None,
                        stashes: Vec::new(),
                        output: "executed".into(),
                    },
                    "repository_root": self.outside_root(directory).to_string_lossy(),
                }))
            }
            "git.v1.worktrees" => {
                let trees = self
                    .trees
                    .lock()
                    .unwrap()
                    .iter()
                    .cloned()
                    .map(|mut tree| {
                        if *self.status_repository_root_outside.lock().unwrap() {
                            tree.repository_root = self.outside_root(root);
                        }
                        tree
                    })
                    .collect::<Vec<_>>();
                Ok(serde_json::json!({
                    "worktrees": trees,
                    "repository_root": self.outside_root(root).to_string_lossy(),
                }))
            }
            "git.v1.worktree" => {
                let id = TaskId::new(
                    payload["worktree_id"]
                        .as_str()
                        .ok_or(BackendStateError::WorkspaceDenied)?,
                );
                let tree = self.tree_for(&id)?;
                Ok(serde_json::json!({ "worktree": tree }))
            }
            "git.v1.create_worktree" => {
                let id = TaskId::new(
                    payload["worktree_id"]
                        .as_str()
                        .ok_or(BackendStateError::WorkspaceDenied)?,
                );
                let path = root.join("trees").join(id.as_str());
                std::fs::create_dir_all(&path).unwrap();
                let tree = TaskWorktree {
                    task_id: id,
                    repository_root: self.outside_root(root),
                    path,
                    base_commit: "abc".into(),
                    state: WorktreeState::Active,
                    conflict: None,
                };
                self.trees.lock().unwrap().push(tree.clone());
                Ok(serde_json::json!({
                    "worktree": tree,
                    "repository_root": self.outside_root(root).to_string_lossy(),
                }))
            }
            "git.v1.import_file" => {
                let tree: TaskWorktree = serde_json::from_value(payload["worktree"].clone())
                    .map_err(|_| BackendStateError::Operation("bad worktree".into()))?;
                Ok(serde_json::json!({ "worktree": tree }))
            }
            "git.v1.discard_worktree" => {
                let blocked = self.blocked_discard.lock().unwrap().take();
                if let Some((entered, release)) = blocked {
                    entered.send(()).unwrap();
                    release.recv().unwrap();
                }
                let mut tree: TaskWorktree = serde_json::from_value(payload["worktree"].clone())
                    .map_err(|_| BackendStateError::Operation("bad worktree".into()))?;
                tree.state = WorktreeState::Discarded;
                if let Some(stored) = self
                    .trees
                    .lock()
                    .unwrap()
                    .iter_mut()
                    .find(|item| item.task_id == tree.task_id)
                {
                    *stored = tree.clone();
                }
                Ok(serde_json::json!({ "worktree": tree }))
            }
            _ => Err(BackendStateError::Unsupported),
        }
    }
}

#[test]
fn worktree_removal_rejects_active_clients_and_reserves_the_directory_during_dispatch() {
    use std::{sync::mpsc, time::Duration};
    let fixture = Fixture::new();
    let parent = fixture.client("parent", "first");
    let Outcome::Worktree(tree) = outcome(execute(&parent, Operation::CreateWorktree)) else {
        panic!("Worktree required")
    };
    let session = backend_state::BackendSession::new(
        parent.session_id().clone(),
        parent.workspace_id().clone(),
    );
    let path = fixture
        .service
        .worktree_path(&session, tree.worktree_id.clone())
        .unwrap();
    let child_id = WorkspaceId::try_new("child").unwrap();
    fixture
        .service
        .register_workspace(WorkspaceRegistration::new(
            child_id.clone(),
            "child",
            path.clone(),
            Arc::new(EmptyFiles),
        ))
        .unwrap();
    let child = fixture.client("child-client", "child");
    fixture.git.calls.lock().unwrap().clear();
    assert!(matches!(
        execute(
            &parent,
            Operation::DiscardWorktree {
                worktree_id: tree.worktree_id.clone()
            }
        ),
        ResponseBody::Error(_)
    ));
    assert!(
        !fixture
            .git
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == "git.v1.discard_worktree"),
        "使用中は拡張の discard を呼ばない"
    );
    drop(child);
    let busy = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let observed = Arc::clone(&busy);
    fixture
        .resources
        .add_check(Arc::new(move |_| {
            Ok(observed.load(std::sync::atomic::Ordering::Acquire))
        }))
        .unwrap();
    assert!(matches!(
        execute(
            &parent,
            Operation::DiscardWorktree {
                worktree_id: tree.worktree_id.clone()
            }
        ),
        ResponseBody::Error(_)
    ));
    assert!(
        !fixture
            .git
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|(name, _)| name == "git.v1.discard_worktree"),
        "PTY 使用中は拡張の discard を呼ばない"
    );
    busy.store(false, std::sync::atomic::Ordering::Release);
    let (entered, started) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *fixture.git.blocked_discard.lock().unwrap() = Some((entered, resume));
    let deleting = std::thread::spawn(move || {
        execute(
            &parent,
            Operation::DiscardWorktree {
                worktree_id: tree.worktree_id,
            },
        )
    });
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(fixture.resources.with_path(&path, || Ok(())).is_err());
    let blocked = EmbeddedClient::connect(
        fixture.service.clone(),
        SessionId::try_new("new-client").unwrap(),
        child_id.clone(),
    );
    assert!(blocked.is_err());
    assert!(
        fixture
            .service
            .register_workspace(WorkspaceRegistration::new(
                WorkspaceId::try_new("new-alias").unwrap(),
                "alias",
                path.clone(),
                Arc::new(EmptyFiles)
            ))
            .is_err()
    );
    let unrelated = fixture.client("unrelated", "second");
    assert!(matches!(
        execute(&unrelated, Operation::GitStatus { worktree: None }),
        ResponseBody::WorkspaceExecute(_)
    ));
    release.send(()).unwrap();
    assert!(matches!(
        deleting.join().unwrap(),
        ResponseBody::WorkspaceExecute(_)
    ));
    assert!(fixture.resources.with_path(&path, || Ok(())).is_ok());
    assert!(
        EmbeddedClient::connect(
            fixture.service.clone(),
            SessionId::try_new("after-removal").unwrap(),
            child_id
        )
        .is_ok()
    );
}
struct Fixture {
    root: tempfile::TempDir,
    other: tempfile::TempDir,
    service: BackendService,
    resources: Arc<backend_state::ResourceGuard>,
    git: Arc<FakeGitExecutor>,
}
impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let git = Arc::new(FakeGitExecutor::default());
        let registrations = [("first", &root), ("second", &other)].map(|(name, directory)| {
            WorkspaceRegistration::new(
                WorkspaceId::try_new(name).unwrap(),
                name,
                directory.path().to_owned(),
                Arc::new(EmptyFiles),
            )
            .with_git_executor(git.clone())
        });
        let state = BackendState::new(registrations)
            .unwrap()
            .with_extension_publishers(["lapis.git", "dev.example.other"])
            .with_git_event_extension("lapis.git");
        let resources = state.resource_guard();
        let service = BackendService::start(state).unwrap();
        Self {
            root,
            other,
            service,
            resources,
            git,
        }
    }
    fn client(&self, name: &str, workspace: &str) -> EmbeddedClient {
        EmbeddedClient::connect(
            self.service.clone(),
            SessionId::try_new(name).unwrap(),
            WorkspaceId::try_new(workspace).unwrap(),
        )
        .unwrap()
    }
}
fn body(workspace: &WorkspaceId, operation: Operation) -> RequestBody {
    RequestBody::WorkspaceExecute(WorkspaceOperationRequest {
        workspace_id: workspace.clone(),
        operation,
    })
}
fn execute(client: &EmbeddedClient, operation: Operation) -> ResponseBody {
    client
        .request(body(client.workspace_id(), operation))
        .unwrap()
}
fn outcome(response: ResponseBody) -> Outcome {
    match response {
        ResponseBody::WorkspaceExecute(value) => value,
        other => panic!("操作失敗: {other:?}"),
    }
}
fn denied(response: ResponseBody) {
    let ResponseBody::Error(error) = response else {
        panic!("拒否されなかった: {response:?}")
    };
    assert_eq!(error.code.as_str(), client_api::FORBIDDEN);
}

#[test]
fn git_wire_operations_translate_to_extension_dispatch_calls() {
    let fixture = Fixture::new();
    let client = fixture.client("dispatch", "first");
    let path = WorkspaceRelativePath::parse("note.txt").unwrap();

    // 読み取り操作: status / repositories / diff / worktrees が git.v1.* へ翻訳される。
    assert!(matches!(
        outcome(execute(&client, Operation::GitRepositories)),
        Outcome::GitRepositories(_)
    ));
    assert!(matches!(
        outcome(execute(
            &client,
            Operation::RepositoryGitStatus {
                repository_id: "root".into()
            }
        )),
        Outcome::RepositoryGitStatus { .. }
    ));
    assert!(matches!(
        outcome(execute(&client, Operation::GitStatus { worktree: None })),
        Outcome::GitStatus(_)
    ));
    assert!(matches!(
        outcome(execute(
            &client,
            Operation::GitDiff {
                path: path.clone(),
                worktree: None
            }
        )),
        Outcome::GitDiff(_)
    ));
    assert!(matches!(
        outcome(execute(&client, Operation::Worktrees)),
        Outcome::Worktrees(_)
    ));
    // 書き込み操作も同じ経路へ翻訳される。
    assert!(matches!(
        outcome(execute(
            &client,
            Operation::GitAction {
                worktree: None,
                request: git::GitActionRequest {
                    action: git::GitAction::Stage {
                        path: "note.txt".into()
                    },
                    expected_head: Some("abc".into()),
                }
            }
        )),
        Outcome::GitAction(_)
    ));
    assert!(matches!(
        outcome(execute(&client, Operation::CreateWorktree)),
        Outcome::Worktree(_)
    ));

    let calls = fixture.git.calls.lock().unwrap();
    let operations: Vec<&str> = calls.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "git.v1.repositories",
        "git.v1.status",
        "git.v1.diff",
        "git.v1.worktrees",
        "git.v1.action",
        "git.v1.create_worktree",
    ] {
        assert!(
            operations.contains(&expected),
            "missing dispatch: {expected}"
        );
    }
    // payload には client wire とは別に、Host が解決した root と workspace_id が載る。
    let status = calls
        .iter()
        .find(|(name, _)| name == "git.v1.status")
        .unwrap();
    assert_eq!(
        status.1["root"].as_str().unwrap(),
        fixture
            .root
            .path()
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert_eq!(status.1["workspace_id"].as_str().unwrap(), "first");
    assert_eq!(
        status.1["directory"].as_str().unwrap(),
        status.1["root"].as_str().unwrap()
    );
}

#[test]
fn git_actions_accept_deleted_parent_directories_without_relaxing_containment() {
    let fixture = Fixture::new();
    let client = fixture.client("deleted-path", "first");
    let stage = |path: &str| Operation::GitAction {
        worktree: None,
        request: git::GitActionRequest {
            action: git::GitAction::Stage { path: path.into() },
            expected_head: Some("abc".into()),
        },
    };
    assert!(matches!(
        execute(&client, stage("deleted/directory/note.txt")),
        ResponseBody::WorkspaceExecute(_)
    ));
    assert!(matches!(
        execute(&client, stage("../outside.txt")),
        ResponseBody::Error(_)
    ));
    std::fs::write(fixture.root.path().join("file"), "content").unwrap();
    assert!(matches!(
        execute(&client, stage("file/note.txt")),
        ResponseBody::Error(_)
    ));
}

#[test]
fn request_capabilities_separate_git_reads_and_writes() {
    let workspace = WorkspaceId::try_new("first").unwrap();
    let id = TaskId::new("tree");
    let path = WorkspaceRelativePath::parse("note.txt").unwrap();
    for (operation, expected) in [
        (
            Operation::GitAction {
                worktree: None,
                request: git::GitActionRequest {
                    action: git::GitAction::History,
                    expected_head: None,
                },
            },
            "workspace.git.read",
        ),
        (
            Operation::GitAction {
                worktree: None,
                request: git::GitActionRequest {
                    action: git::GitAction::Stage {
                        path: "note.txt".into(),
                    },
                    expected_head: Some("abc".into()),
                },
            },
            "workspace.git.write",
        ),
        (
            Operation::GitStatus { worktree: None },
            "workspace.git.read",
        ),
        (
            Operation::GitDiff {
                path: path.clone(),
                worktree: Some(id.clone()),
            },
            "workspace.git.read",
        ),
        (Operation::Worktrees, "workspace.git.read"),
        (Operation::CreateWorktree, "workspace.git.write"),
        (
            Operation::ImportFile {
                worktree_id: id.clone(),
                path,
            },
            "workspace.git.write",
        ),
        (
            Operation::DiscardWorktree { worktree_id: id },
            "workspace.git.write",
        ),
    ] {
        assert_eq!(
            operation.is_mutation(),
            matches!(expected, "workspace.git.write")
        );
        let request = body(&workspace, operation);
        assert_eq!(request.required_capability(), expected);
        assert_eq!(request.workspace_id(), Some(&workspace));
    }
}

#[test]
fn foreign_workspace_worktree_operations_are_denied_before_dispatch_calls() {
    let fixture = Fixture::new();
    let first = fixture.client("one", "first");
    let second = fixture.client("two", "second");
    let Outcome::Worktree(created) = outcome(execute(&first, Operation::CreateWorktree)) else {
        panic!("worktree が必要")
    };
    let tree = created.worktree_id;
    fixture.git.calls.lock().unwrap().clear();
    for operation in [
        Operation::GitAction {
            worktree: None,
            request: git::GitActionRequest {
                action: git::GitAction::History,
                expected_head: None,
            },
        },
        Operation::Worktrees,
        Operation::GitStatus { worktree: None },
    ] {
        denied(
            second
                .request(body(first.workspace_id(), operation))
                .unwrap(),
        );
    }
    for operation in [
        Operation::GitAction {
            worktree: Some(tree.clone()),
            request: git::GitActionRequest {
                action: git::GitAction::Stage {
                    path: "note.txt".into(),
                },
                expected_head: Some("abc".into()),
            },
        },
        Operation::GitStatus {
            worktree: Some(tree.clone()),
        },
        Operation::GitDiff {
            worktree: Some(tree.clone()),
            path: WorkspaceRelativePath::parse("note.txt").unwrap(),
        },
        Operation::ImportFile {
            worktree_id: tree.clone(),
            path: WorkspaceRelativePath::parse("note.txt").unwrap(),
        },
        Operation::DiscardWorktree { worktree_id: tree },
    ] {
        denied(execute(&second, operation));
    }
    // worktree 検索の dispatch は呼ばれるが、結果の検証で拒否され、
    // 実行系（action / import / discard など）の dispatch は呼ばれない。
    let calls = fixture.git.calls.lock().unwrap();
    assert!(
        !calls.is_empty() && calls.iter().all(|(name, _)| name == "git.v1.worktree"),
        "実行系の dispatch は呼ばれない: {calls:?}"
    );
}

#[test]
fn worktree_id_traversal_is_rejected_before_dispatch_calls() {
    let fixture = Fixture::new();
    let client = fixture.client("one", "first");
    for invalid in [
        "",
        ".",
        "..",
        "../escape",
        "..\\escape",
        "/absolute",
        "C:\\escape",
        "nested/task",
        "nested\\task",
    ] {
        denied(execute(
            &client,
            Operation::GitStatus {
                worktree: Some(TaskId::new(invalid)),
            },
        ));
        denied(execute(
            &client,
            Operation::DiscardWorktree {
                worktree_id: TaskId::new(invalid),
            },
        ));
    }
    assert!(fixture.git.calls.lock().unwrap().is_empty());
}

#[test]
fn parent_repository_cannot_be_exposed_by_a_nested_workspace() {
    let fixture = Fixture::new();
    let client = fixture.client("one", "first");
    *fixture.git.status_repository_root_outside.lock().unwrap() = true;
    for operation in [
        Operation::GitStatus { worktree: None },
        Operation::GitDiff {
            path: WorkspaceRelativePath::parse("note.txt").unwrap(),
            worktree: None,
        },
        Operation::Worktrees,
        Operation::CreateWorktree,
    ] {
        denied(execute(&client, operation));
    }
    assert!(fixture.git.trees.lock().unwrap().is_empty());
}

#[test]
fn server_generated_worktree_ids_are_unique_and_safe() {
    let fixture = Fixture::new();
    let client = fixture.client("one", "first");
    let Outcome::Worktree(first) = outcome(execute(&client, Operation::CreateWorktree)) else {
        panic!("worktree が必要")
    };
    let Outcome::Worktree(second) = outcome(execute(&client, Operation::CreateWorktree)) else {
        panic!("worktree が必要")
    };
    assert_ne!(first.worktree_id, second.worktree_id);
    assert!(
        first
            .worktree_id
            .as_str()
            .bytes()
            .all(|value| value.is_ascii_alphanumeric() || value == b'-' || value == b'_')
    );
}

#[test]
fn parent_repository_worktrees_cannot_authorize_nested_workspace_access() {
    let fixture = Fixture::new();
    let client = fixture.client("one", "first");
    fixture.git.trees.lock().unwrap().push(TaskWorktree {
        task_id: TaskId::new("parent-tree"),
        repository_root: fixture.root.path().parent().unwrap().to_owned(),
        path: fixture.other.path().canonicalize().unwrap(),
        base_commit: "abc".into(),
        state: WorktreeState::Active,
        conflict: None,
    });
    denied(execute(
        &client,
        Operation::DiscardWorktree {
            worktree_id: TaskId::new("parent-tree"),
        },
    ));
    // worktree dispatch 自体は呼ばれるが、結果の検証で拒否される。
    let calls = fixture.git.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "git.v1.worktree");
}

#[test]
fn git_snapshots_reject_absolute_backend_file_paths() {
    let fixture = Fixture::new();
    let client = fixture.client("one", "first");
    fixture
        .git
        .status_files
        .lock()
        .unwrap()
        .push(git::GitFileSnapshot {
            path: fixture
                .other
                .path()
                .join("secret.txt")
                .to_string_lossy()
                .into_owned(),
            old_path: None,
            kind: git::ChangeKind::Modified,
            staged: false,
        });
    denied(execute(&client, Operation::GitStatus { worktree: None }));
}

#[test]
fn slow_git_dispatch_does_not_block_documents_or_other_workspaces() {
    use std::sync::mpsc;
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let git = Arc::new(FakeGitExecutor::default());
    let registrations = [("first", &root), ("second", &other)].map(|(name, directory)| {
        WorkspaceRegistration::new(
            WorkspaceId::try_new(name).unwrap(),
            name,
            directory.path().to_owned(),
            Arc::new(EmptyFiles),
        )
        .with_git_executor(git.clone())
    });
    let service = BackendService::start(BackendState::new(registrations).unwrap()).unwrap();
    let connect = |name: &str, workspace: &str| {
        EmbeddedClient::connect(
            service.clone(),
            SessionId::try_new(name).unwrap(),
            WorkspaceId::try_new(workspace).unwrap(),
        )
        .unwrap()
    };
    let slow = connect("slow-git", "first");
    let documents = connect("documents", "first");
    let second = connect("other-workspace", "second");
    let (entered, started) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    *git.blocked_status.lock().unwrap() = Some((entered, resume));
    let slow_thread =
        std::thread::spawn(move || execute(&slow, Operation::GitStatus { worktree: None }));
    started.recv_timeout(Duration::from_secs(2)).unwrap();
    let (respond, receive) = mpsc::channel();
    let document_thread = std::thread::spawn(move || {
        let document = documents
            .request(RequestBody::DocumentUntitled(
                client_api::DocumentUntitledRequest {
                    workspace_id: documents.workspace_id().clone(),
                },
            ))
            .unwrap();
        let other = execute(&second, Operation::GitStatus { worktree: None });
        respond.send((document, other)).unwrap();
    });
    let independent = receive.recv_timeout(Duration::from_secs(2));
    release.send(()).unwrap();
    assert!(matches!(
        slow_thread.join().unwrap(),
        ResponseBody::WorkspaceExecute(_)
    ));
    document_thread.join().unwrap();
    let (document, other) = independent.expect("拡張ディスパッチは Runtime worker を塞がない");
    assert!(matches!(document, ResponseBody::DocumentUntitled(_)));
    assert!(matches!(other, ResponseBody::WorkspaceExecute(_)));
}

#[test]
fn operation_errors_are_distinguishable_without_exposing_native_details() {
    let fixture = Fixture::new();
    let client = fixture.client("errors", "first");
    *fixture.git.fail_worktree_lookup.lock().unwrap() = true;
    let response = execute(
        &client,
        Operation::GitStatus {
            worktree: Some(TaskId::new("missing")),
        },
    );
    let ResponseBody::Error(error) = response else {
        panic!("Expected error")
    };
    assert_eq!(error.detail.as_deref(), Some("Git repository not found"));
    assert!(
        !error
            .detail
            .unwrap()
            .contains(&fixture.root.path().to_string_lossy().to_string())
    );
}

#[test]
fn git_extension_events_are_rebroadcast_as_legacy_git_events() {
    use std::time::Duration;
    let fixture = Fixture::new();
    let client = fixture.client("events", "first");
    let events = client.subscribe().unwrap();

    // repositories_changed: 1 回目は cache の初期化だけで event は出ず、
    // 一覧が変わると legacy event として届き、cache にも載る。
    fixture
        .service
        .publish_extension_event(
            WorkspaceId::try_new("first").unwrap(),
            "lapis.git",
            "git.repositories_changed",
            client_api::ExtensionEventPayload::try_new(serde_json::json!({
                "repositories": [{ "id": "root", "path": null }]
            }))
            .unwrap(),
        )
        .unwrap();
    fixture
        .service
        .publish_extension_event(
            WorkspaceId::try_new("first").unwrap(),
            "lapis.git",
            "git.repositories_changed",
            client_api::ExtensionEventPayload::try_new(serde_json::json!({
                "repositories": [
                    { "id": "root", "path": null },
                    { "id": "path:frontend", "path": "frontend" }
                ]
            }))
            .unwrap(),
        )
        .unwrap();
    // status_changed: GitStatusChanged として再配信され、snapshot にも反映される。
    fixture
        .service
        .publish_extension_event(
            WorkspaceId::try_new("first").unwrap(),
            "lapis.git",
            "git.status_changed",
            client_api::ExtensionEventPayload::try_new(
                serde_json::to_value(git::GitRepositoryStatus {
                    repository_id: "root".into(),
                    status: git::GitSnapshot {
                        workspace_id: editor_core::WorkspaceId::new("first"),
                        worktree_id: None,
                        revision: 3,
                        branch: "main".into(),
                        head: "abc".into(),
                        files: vec![git::GitFileSnapshot {
                            path: "note.txt".into(),
                            old_path: None,
                            kind: git::ChangeKind::Modified,
                            staged: false,
                        }],
                    },
                })
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    // worktrees_changed も legacy event として届く。
    fixture
        .service
        .publish_extension_event(
            WorkspaceId::try_new("first").unwrap(),
            "lapis.git",
            "git.worktrees_changed",
            client_api::ExtensionEventPayload::try_new(serde_json::json!({
                "worktree": {
                    "workspace_id": "first",
                    "worktree_id": "task-1",
                    "base_commit": "abc",
                    "state": "active",
                    "conflict": null,
                }
            }))
            .unwrap(),
        )
        .unwrap();

    let mut seen = std::collections::HashSet::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while seen.len() < 3 {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .unwrap();
        match event.body {
            client_api::EventBody::GitRepositoriesChanged { .. } => {
                seen.insert("repositories");
            }
            client_api::EventBody::GitStatusChanged { repository, .. } => {
                assert_eq!(repository.repository_id, "root");
                assert_eq!(repository.status.revision, 3);
                assert_eq!(repository.status.files[0].path, "note.txt");
                seen.insert("status");
            }
            client_api::EventBody::GitWorktreesChanged { .. } => {
                seen.insert("worktrees");
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    // snapshot.resync の git_repositories は拡張イベント由来の cache から応答する。
    let snapshot = client
        .request(RequestBody::SnapshotResync(client_api::SnapshotRequest {
            workspace_id: client.workspace_id().clone(),
            reason: client_api::SnapshotReason::Reconnect,
        }))
        .unwrap();
    let ResponseBody::SnapshotResync(snapshot) = snapshot else {
        panic!("snapshot required")
    };
    assert_eq!(snapshot.snapshot.git_repositories.len(), 1);
    assert_eq!(snapshot.snapshot.git_repositories[0].repository_id, "root");

    // stale な status は再配信されない。
    fixture
        .service
        .publish_extension_event(
            WorkspaceId::try_new("first").unwrap(),
            "lapis.git",
            "git.status_changed",
            client_api::ExtensionEventPayload::try_new(
                serde_json::to_value(git::GitRepositoryStatus {
                    repository_id: "root".into(),
                    status: git::GitSnapshot {
                        revision: 2,
                        ..fixture.git.snapshot("first", None)
                    },
                })
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    let event = events.recv_timeout(Duration::from_secs(1));
    assert!(event.is_err(), "stale な status は event を消費しない");
}

#[test]
fn git_bridge_only_applies_to_the_registered_git_extension() {
    use std::time::Duration;
    let fixture = Fixture::new();
    let client = fixture.client("bridge", "first");
    let events = client.subscribe().unwrap();
    // git bridge に未登録の拡張の同名 topic は、従来どおり extension.event として配信される。
    fixture
        .service
        .publish_extension_event(
            WorkspaceId::try_new("first").unwrap(),
            "dev.example.other",
            "git.status_changed",
            client_api::ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
        )
        .unwrap();
    let event = events.recv_timeout(Duration::from_secs(3)).unwrap();
    let client_api::EventBody::ExtensionEvent {
        extension_id,
        topic,
        ..
    } = event.body
    else {
        panic!("extension.event として配信されるべき: {event:?}")
    };
    assert_eq!(extension_id, "dev.example.other");
    assert_eq!(topic, "git.status_changed");

    // extension_publishers に未登録の拡張は拒否される。
    let rejected = fixture.service.publish_extension_event(
        WorkspaceId::try_new("first").unwrap(),
        "dev.example.stranger",
        "git.status_changed",
        client_api::ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
    );
    assert!(rejected.is_err());
}
