//! 実 git worktree を使う統合テスト (#446 part 3)。
//!
//! #446 part 2 で Host は git を実行しなくなり、worktree 操作は git 拡張への dispatch 経由に
//! なったため、これらのテストは実 git 拡張（native package）を導入した Host でだけ意味を持つ。
//! extensions route（Windows）で実行する。fixture が無い環境（desktop route など）では実 git を
//! 実行せず pass する。fixture は環境変数で絶対 path を渡す（CI は `{root}` で展開する）:
//! - `LAPIS_GIT_EXTENSION_DLL`: `cargo build -p ext-git-native` の成果物
//! - `LAPIS_DEV_EXTENSION_HOST`: `cargo build -p host-extension-runtime --bin lapis-extension-host` の成果物
//!
//! extensions route は `LAPIS_REQUIRE_GIT_FIXTURE=1` を渡す。この環境変数があるときに
//! fixture が無ければ失敗するため、route の緑は実 git を実行したことを意味する。

use app_persistence::{LocalConversationRepository, LocalWorkspaceStateRepository};
use client_state::{ConversationSession, EditorSession, SourceRole, WorkspaceDialog};
use client_terminal_state::TerminalSession;
use host_app::BackendHost;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod git_host_support;

use base64::Engine as _;
use ed25519_dalek::SigningKey;
use git_host_support::package::{STANDARD, TEST_KEY_ID, fixture, write_git_package};

struct NoDialog;

impl WorkspaceDialog for NoDialog {
    fn choose_workspace_path(&self) -> Option<PathBuf> {
        None
    }
    fn choose_save_path(&self, _: &str) -> Option<PathBuf> {
        None
    }
}

fn terminal_test_backend(host: &BackendHost) -> Arc<dyn protocol_types::terminal::TerminalBackend> {
    let client: host_app::BackendClient = host.clone().into();
    client.terminals()
}

/// git 拡張を導入・有効化し、両方の git 能力を承認した状態で起動した Host を返す。
fn git_extension_host() -> Option<(tempfile::TempDir, BackendHost)> {
    let (dll, _worker) = match fixture() {
        Some(fixture) => fixture,
        None => {
            eprintln!("skip: git extension fixture is not available");
            return None;
        }
    };
    let image = std::fs::read(&dll).ok()?;
    let state = tempfile::tempdir().ok()?;
    let key = SigningKey::from_bytes(&[42; 32]);
    let extensions_dir = state.path().join("extensions");
    std::fs::create_dir_all(&extensions_dir).ok()?;
    std::fs::write(
        extensions_dir.join("trusted-keys.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "keys": { TEST_KEY_ID: STANDARD.encode(key.verifying_key().to_bytes()) },
        }))
        .unwrap(),
    )
    .ok()?;
    let package = write_git_package(state.path(), &image, &key);
    let installer =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).ok()?;
    let outcome = installer.install_extension(&package, true).ok()?;
    assert!(outcome.is_installed(), "install outcome: {outcome:?}");
    drop(installer);

    let host = BackendHost::start_development_with_state_directory(state.path().to_owned()).ok()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match host.extension_host_status() {
            Some(host_extension_runtime::supervisor::SupervisorStatus::Running {
                active,
                failed,
                ..
            }) => {
                assert!(failed.is_empty(), "git 拡張の起動に失敗: {failed:?}");
                assert!(
                    active.iter().any(|id| id == "snowfairy.git"),
                    "active: {active:?}"
                );
                break;
            }
            Some(host_extension_runtime::supervisor::SupervisorStatus::Stopped { reason }) => {
                panic!("拡張ホストが停止しました: {reason}")
            }
            _ => {}
        }
        assert!(Instant::now() < deadline, "git 拡張の起動がタイムアウト");
        std::thread::sleep(Duration::from_millis(50));
    }
    for capability in ["workspace.git.read", "workspace.git.write"] {
        let listed = host.extension_capabilities("snowfairy.git").ok()?;
        let entry = listed
            .capabilities
            .iter()
            .find(|entry| entry.id == capability)?;
        host.set_extension_capability(&protocol_wire::HostExtensionSetCapabilityRequest {
            id: "snowfairy.git".to_owned(),
            manifest_digest: listed.manifest_digest.clone(),
            capability: capability.to_owned(),
            version: entry.version.clone(),
            approved: true,
        })
        .ok()?;
    }
    Some((state, host))
}

#[test]
fn unused_worktree_can_be_removed_after_switching_back_and_catalog_save_must_succeed_first() {
    use client_state::{ConversationRecord, ConversationRepository, ConversationState, Project};
    use protocol_types::editor_core::ConversationId;
    use protocol_types::workspace::WorkspaceError;
    struct Repository {
        inner: LocalConversationRepository,
        fail: std::sync::atomic::AtomicBool,
    }
    impl ConversationRepository for Repository {
        fn load(&self) -> Result<ConversationState, WorkspaceError> {
            self.inner.load()
        }
        fn save(
            &self,
            expected: &ConversationState,
            projects: &[Project],
            records: &[ConversationRecord],
            active: &ConversationId,
        ) -> Result<(), WorkspaceError> {
            if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(WorkspaceError::new("injected save failure"));
            }
            self.inner.save(expected, projects, records, active)
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    git(&root, &["config", "user.name", "Snowfairy Test"]);
    git(&root, &["config", "user.email", "test@example.invalid"]);
    git(
        &root,
        &[
            "-c",
            "core.hooksPath=",
            "commit",
            "--allow-empty",
            "-m",
            "initial",
        ],
    );
    let Some((_state, host)) = git_extension_host() else {
        return;
    };
    let mut editor = EditorSession::new_empty(
        host.workspaces(),
        Arc::new(NoDialog),
        Arc::new(LocalWorkspaceStateRepository::new(root.join("editor.json"))),
        host.documents(),
    );
    editor.open_workspace(root.clone()).unwrap();
    let repository = Arc::new(Repository {
        inner: LocalConversationRepository::new(root.join("conversations.json")),
        fail: Default::default(),
    });
    let mut tasks = ConversationSession::new(repository.clone(), editor.snapshot());
    let git = git_host_support::TestGit::new(&host);
    let environments = git.environments();
    let workspace = editor.workspace_id().unwrap().clone();
    let tree = git.create_worktree(&workspace);
    let path = git.open_worktree(&workspace, &tree);
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), Some(&tree))
        .unwrap();
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), None)
        .unwrap();
    assert_eq!(tasks.active_record().unwrap().parked_sources.len(), 1);
    repository
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(
        tasks
            .discard_worktree(&mut editor, Some(environments.as_ref()), &tree)
            .is_err()
    );
    assert!(path.is_dir());
    assert_eq!(tasks.active_record().unwrap().parked_sources.len(), 1);
    repository
        .fail
        .store(false, std::sync::atomic::Ordering::SeqCst);
    std::fs::write(path.join("untracked.txt"), "keep").unwrap();
    assert!(
        tasks
            .discard_worktree(&mut editor, Some(environments.as_ref()), &tree)
            .is_err()
    );
    assert!(path.is_dir());
    assert_eq!(tasks.active_record().unwrap().parked_sources.len(), 1);
    let restored = ConversationSession::new(repository.clone(), Default::default());
    assert_eq!(restored.active_record().unwrap().parked_sources.len(), 1);
    std::fs::remove_file(path.join("untracked.txt")).unwrap();
    tasks
        .discard_worktree(&mut editor, Some(environments.as_ref()), &tree)
        .unwrap();
    assert!(!path.exists());
    assert!(tasks.active_record().unwrap().parked_sources.is_empty());
    let reloaded = ConversationSession::new(repository, Default::default());
    assert!(reloaded.load_error().is_none());
    assert!(reloaded.active_record().unwrap().parked_sources.is_empty());
}

fn git(root: &std::path::Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    command.current_dir(root).args(args);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
    ] {
        command.env_remove(name);
    }
    if let Some(parent) = root.parent() {
        command.env("GIT_CEILING_DIRECTORIES", parent);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn conversation_worktree_roundtrip_preserves_drafts_terminals_and_source_identity() {
    let Some((_state, host)) = git_extension_host() else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let primary = directory.path().join("primary");
    let sub = directory.path().join("sub");
    let tree_path = directory.path().join("topic");
    for root in [&primary, &sub] {
        std::fs::create_dir(root).unwrap();
        git(root, &["init", "-b", "main"]);
        git(root, &["config", "user.name", "Snowfairy Test"]);
        git(root, &["config", "user.email", "test@example.invalid"]);
        git(root, &["config", "core.autocrlf", "false"]);
        git(
            root,
            &[
                "config",
                "core.hooksPath",
                directory.path().join("no-hooks").to_str().unwrap(),
            ],
        );
        std::fs::write(root.join("note.ts"), "base").unwrap();
        git(root, &["add", "note.ts"]);
        git(root, &["commit", "-m", "initial"]);
    }
    git(
        &primary,
        &[
            "worktree",
            "add",
            "-b",
            "topic",
            tree_path.to_str().unwrap(),
        ],
    );
    let primary = primary.canonicalize().unwrap();
    let sub = sub.canonicalize().unwrap();
    let tree_path = tree_path.canonicalize().unwrap();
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
    let project = tasks.projects()[0].id().clone();
    tasks
        .register_source(&mut editor, &project, sub.clone())
        .unwrap();
    let task = tasks
        .create_conversation(&mut editor, &project, primary.clone(), Some(sub.clone()))
        .unwrap();
    let git = git_host_support::TestGit::new(&host);
    let environments = git.environments();
    let trees = git.worktrees(editor.workspace_id().unwrap());
    assert_eq!(trees.len(), 1);
    let tree = trees[0].clone();
    editor.open_path(primary.join("note.ts")).unwrap();
    editor.replace_range(0..4, "primary draft").unwrap();
    let primary_document = editor.active_document_id().cloned();
    let mut terminal = TerminalSession::new(terminal_test_backend(&host));
    let id = terminal.start(&primary, 80, 24).unwrap();
    tasks
        .capture(&mut editor, Default::default(), terminal.terminals())
        .unwrap();
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), Some(&tree))
        .unwrap();
    assert_eq!(editor.workspace_root(), Some(tree_path.as_path()));
    assert_eq!(tasks.active_id(), &task);
    assert_eq!(tasks.projects()[0].sources().count(), 2);
    assert!(tasks.active_record().unwrap().terminals.is_empty());
    editor.open_path(tree_path.join("note.ts")).unwrap();
    editor.replace_range(0..4, "worktree draft").unwrap();
    let tree_document = editor.active_document_id().cloned();
    tasks.capture(&mut editor, Default::default(), &[]).unwrap();
    tasks.switch_source(&mut editor, SourceRole::Sub).unwrap();
    assert!(
        tasks
            .set_worktree(&mut editor, Some(environments.as_ref()), Some(&tree))
            .is_err()
    );
    assert_eq!(editor.workspace_root(), Some(sub.as_path()));
    tasks
        .switch_source(&mut editor, SourceRole::Primary)
        .unwrap();
    assert_eq!(editor.active_text().unwrap(), "worktree draft");
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), None)
        .unwrap();
    assert_eq!(editor.active_document_id(), primary_document.as_ref());
    assert_eq!(editor.active_text().unwrap(), "primary draft");
    assert_eq!(tasks.active_record().unwrap().terminals.len(), 1);
    let saved = tasks.active_record().unwrap().clone();
    assert!(
        tasks
            .discard_worktree(&mut editor, Some(environments.as_ref()), &tree)
            .is_err()
    );
    assert!(tree_path.is_dir());
    assert_eq!(tasks.active_record().unwrap(), &saved);
    terminal
        .input(
            &id,
            if cfg!(windows) {
                "Write-Output ('WORKTREE_' + 'ALIVE')\r"
            } else {
                "printf 'WORKTREE_%s\\n' ALIVE\r"
            },
        )
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        terminal.drain().unwrap();
        if terminal.terminals()[0]
            .screen
            .plain_text()
            .contains("WORKTREE_ALIVE")
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "Worktree切替後のPTYが入力に応答しません"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), Some(&tree))
        .unwrap();
    assert_eq!(editor.active_document_id(), tree_document.as_ref());
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), Some(&tree))
        .unwrap();
    let original_tree = git.worktrees(editor.workspace_id().unwrap()).remove(0);
    tasks
        .set_worktree(
            &mut editor,
            Some(environments.as_ref()),
            Some(&original_tree),
        )
        .unwrap();
    assert_eq!(editor.workspace_root(), Some(primary.as_path()));
    assert_eq!(editor.active_text().unwrap(), "primary draft");
    tasks
        .set_worktree(&mut editor, Some(environments.as_ref()), Some(&tree))
        .unwrap();
    let reloaded = ConversationSession::new(repository, Default::default());
    assert!(reloaded.load_error().is_none());
    reloaded.restore_active(&mut editor).unwrap();
    assert_eq!(editor.active_text().unwrap(), "worktree draft");
    assert_eq!(
        std::fs::read_to_string(primary.join("note.ts")).unwrap(),
        "base"
    );
    assert_eq!(
        std::fs::read_to_string(tree_path.join("note.ts")).unwrap(),
        "base"
    );
    terminal.terminate(&id).unwrap();
}
