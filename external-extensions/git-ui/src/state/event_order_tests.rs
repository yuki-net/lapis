use super::*;
use ext_git_contract::GitAction;
use gpui::AppContext;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

struct Backend {
    entered: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    trees: Mutex<Vec<ext_git_contract::WorktreeSnapshot>>,
}
impl ext_git_contract::GitConnection for Backend {
    fn repositories(
        &self,
        _: &WorkspaceId,
    ) -> Result<Vec<ext_git_contract::GitRepositorySnapshot>, ext_git_contract::GitError> {
        Ok(vec![ext_git_contract::GitRepositorySnapshot {
            id: "root".into(),
            path: None,
        }])
    }
    fn repository_status(
        &self,
        workspace: &WorkspaceId,
        _: &str,
    ) -> Result<GitSnapshot, ext_git_contract::GitError> {
        self.status(workspace, None)
    }
    fn status(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
    ) -> Result<GitSnapshot, ext_git_contract::GitError> {
        Ok(GitSnapshot {
            workspace_id: workspace.clone(),
            worktree_id: worktree.cloned(),
            revision: 1,
            branch: "main".into(),
            head: "abc".into(),
            files: vec![],
        })
    }
    fn worktrees(
        &self,
        _: &WorkspaceId,
    ) -> Result<Vec<ext_git_contract::WorktreeSnapshot>, ext_git_contract::GitError> {
        Ok(self.trees.lock().unwrap().clone())
    }
    fn execute(
        &self,
        _: &WorkspaceId,
        _: Option<&TaskId>,
        _: GitActionRequest,
    ) -> Result<ext_git_contract::GitActionResult, ext_git_contract::GitError> {
        self.entered.send(()).unwrap();
        self.release.lock().unwrap().recv().unwrap();
        Err(ext_git_contract::GitError::new(
            ext_git_contract::GitErrorKind::Io,
            "mutation failed",
        ))
    }
    fn diff(
        &self,
        _: &WorkspaceId,
        _: Option<&TaskId>,
        _: &str,
    ) -> Result<GitDiffSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
    fn create_worktree(
        &self,
        _: &WorkspaceId,
    ) -> Result<ext_git_contract::WorktreeSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
    fn import_file(
        &self,
        _: &WorkspaceId,
        _: &TaskId,
        _: &str,
    ) -> Result<ext_git_contract::WorktreeSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
    fn discard_worktree(
        &self,
        _: &WorkspaceId,
        _: &TaskId,
    ) -> Result<ext_git_contract::WorktreeSnapshot, ext_git_contract::GitError> {
        unreachable!()
    }
}

#[test]
fn repository_merge_preserves_membership_and_newest_revision() {
    let workspace = WorkspaceId::new("workspace");
    let repository = |id: &str| ext_git_contract::GitRepositorySnapshot {
        id: id.into(),
        path: Some(id.into()),
    };
    let status = |revision: u64| GitSnapshot {
        workspace_id: workspace.clone(),
        worktree_id: None,
        revision,
        branch: "main".into(),
        head: revision.to_string(),
        files: vec![],
    };

    let merged = merge_repository_statuses(
        vec![(repository("frontend"), status(2))],
        vec![
            (repository("frontend"), status(3)),
            (repository("backend"), status(9)),
        ],
    );
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].0.id, "frontend");
    assert_eq!(merged[0].1.revision, 3);

    let authoritative_snapshot = merge_repository_statuses(
        vec![
            (repository("frontend"), status(2)),
            (repository("backend"), status(1)),
        ],
        vec![(repository("frontend"), status(4))],
    );
    assert_eq!(authoritative_snapshot.len(), 2);
    assert_eq!(authoritative_snapshot[0].1.revision, 4);
    assert_eq!(authoritative_snapshot[1].1.revision, 1);
}

#[gpui::test]
fn status_event_does_not_hide_mutation_failure(cx: &mut gpui::TestAppContext) {
    let (entered, wait) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let backend = Arc::new(Backend {
        entered,
        release: Mutex::new(resume),
        trees: Mutex::new(Vec::new()),
    });
    let workspace = WorkspaceId::new("workspace");
    let mut session = GitSession::new(backend);
    session.refresh(&workspace).unwrap();
    let feature = cx.update(|cx| cx.new(|cx| GitFeature::new(session, cx)));
    feature.update(cx, |git, cx| {
        git.workspace = Some(workspace.clone());
        git.submit(
            GitOperation::Action(
                None,
                GitActionRequest {
                    action: GitAction::Stage {
                        path: "file".into(),
                    },
                    expected_head: None,
                },
            ),
            cx,
        );
    });
    wait.recv_timeout(Duration::from_secs(3)).unwrap();
    feature.update(cx, |git, cx| {
        git.submit(
            GitOperation::ApplyUpdate(ext_git_contract::GitUpdate::Changed(
                ext_git_contract::GitRepositoryStatus {
                    repository_id: "root".into(),
                    status: GitSnapshot {
                        workspace_id: workspace.clone(),
                        worktree_id: None,
                        revision: 2,
                        branch: "main".into(),
                        head: "abc".into(),
                        files: vec![],
                    },
                },
            )),
            cx,
        );
    });
    release.send(()).unwrap();
    let deadline = client_ui_kit::time::Instant::now() + Duration::from_secs(3);
    loop {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        if cx.update(|cx| feature.read(cx).pending == 0) {
            break;
        }
        assert!(client_ui_kit::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    cx.update(|cx| {
        assert!(feature.read(cx).message.contains("mutation failed"));
        assert_eq!(
            feature.read(cx).snapshot.status.as_ref().unwrap().revision,
            2
        );
    });
}

#[test]
fn worktree_refresh_reconciles_new_and_removed_instances() {
    let (entered, _) = mpsc::channel();
    let (_, resume) = mpsc::channel();
    let backend = Arc::new(Backend {
        entered,
        release: Mutex::new(resume),
        trees: Mutex::new(Vec::new()),
    });
    let workspace = WorkspaceId::new("workspace");
    let id = TaskId::new("worktree");
    let mut session = GitSession::new(backend.clone());
    session.refresh(&workspace).unwrap();
    backend
        .trees
        .lock()
        .unwrap()
        .push(ext_git_contract::WorktreeSnapshot {
            workspace_id: workspace,
            worktree_id: id.clone(),
            base_commit: "abc".into(),
            state: ext_git_contract::WorktreeState::Active,
            conflict: None,
        });
    session.refresh_worktrees().unwrap();
    assert_eq!(session.worktree_statuses()[0].0, id);
    backend.trees.lock().unwrap().clear();
    session.refresh_worktrees().unwrap();
    assert!(session.worktree_statuses().is_empty());
}
