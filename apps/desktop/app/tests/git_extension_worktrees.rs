//! 実 git worktree を使う統合テスト (#446 part 3)。
//!
//! #446 part 2 で Host は git を実行しなくなり、worktree 操作は git 拡張への dispatch 経由に
//! なったため、これらのテストは実 git 拡張（native package）を導入した Host でだけ意味を持つ。
//! extensions route（Windows）で実行する。fixture が無い環境（desktop route など）では実 git を
//! 実行せず pass する。fixture は環境変数で絶対 path を渡す（CI は `{root}` で展開する）:
//! - `LAPIS_GIT_EXTENSION_DLL`: `cargo build -p git-extension-native` の成果物
//! - `LAPIS_DEV_EXTENSION_HOST`: `cargo build -p extension-runtime --bin lapis-extension-host` の成果物
//!
//! extensions route は `LAPIS_REQUIRE_GIT_FIXTURE=1` を渡す。この環境変数があるときに
//! fixture が無ければ失敗するため、route の緑は実 git を実行したことを意味する。

use desktop_client::{ConversationSession, EditorSession, SourceRole, WorkspaceDialog};
use host::BackendHost;
use persistence::{LocalConversationRepository, LocalWorkspaceStateRepository};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminal_state::TerminalSession;

mod git_host_support;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer as _, SigningKey};
use sha2::Digest as _;

struct NoDialog;

impl WorkspaceDialog for NoDialog {
    fn choose_workspace_path(&self) -> Option<PathBuf> {
        None
    }
    fn choose_save_path(&self, _: &str) -> Option<PathBuf> {
        None
    }
}

fn terminal_test_backend(host: &BackendHost) -> Arc<dyn terminal::TerminalBackend> {
    let client: host::BackendClient = host.clone().into();
    client.terminals()
}

/// テスト用の署名鍵。リポジトリの鍵ではない。
const TEST_KEY_ID: &str = "lapis-git-e2e-test";

/// 実行環境に fixture があるか。無ければ実 git を実行せず None を返す。
///
/// extensions route は `LAPIS_REQUIRE_GIT_FIXTURE=1` を渡す。その環境で fixture が
/// 無い場合は失敗させ、route が緑でも実際には何も実行していない状態を防ぐ。
fn fixture() -> Option<(PathBuf, PathBuf)> {
    let resolved = resolve_fixture();
    if resolved.is_none() {
        assert!(
            std::env::var_os("LAPIS_REQUIRE_GIT_FIXTURE").is_none(),
            "git 拡張の fixture がありません: LAPIS_GIT_EXTENSION_DLL / LAPIS_DEV_EXTENSION_HOST"
        );
        eprintln!("git 拡張の fixture が無いため、この環境では実 git を実行しません");
    }
    resolved
}

fn resolve_fixture() -> Option<(PathBuf, PathBuf)> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return None;
    }
    let resolve = |name: &str| {
        let value = std::env::var_os(name)?;
        let path = PathBuf::from(value);
        path.is_file().then_some(path)
    };
    Some((
        resolve("LAPIS_GIT_EXTENSION_DLL")?,
        resolve("LAPIS_DEV_EXTENSION_HOST")?,
    ))
}

/// 署名済みの git 拡張 package を作る。native image は信頼済み鍵の署名が必要なため署名する。
fn write_git_package(directory: &Path, image: &[u8], key: &SigningKey) -> PathBuf {
    let manifest = serde_json::json!({
        "schema": 2,
        "kind": "extension",
        "id": "lapis.git",
        "version": "1.0.0",
        "requires": [
            {"contract": "lapis.extension", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "lapis.extension.lifecycle", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "lapis.extension.dispatch", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "lapis.extension.native-abi", "minimum": "1.0.0", "maximum": "1.0.0"},
        ],
        "capabilities": [
            {"id": "workspace.git.read", "version": "1.0.0"},
            {"id": "workspace.git.write", "version": "1.0.0"},
        ],
        "files": [{
            "path": "native/windows-x86_64.dll",
            "sha256": format!("{:x}", sha2::Sha256::digest(image)),
        }],
        "key_id": TEST_KEY_ID,
    });
    // 署名対象は signature を除いた manifest の正規化 bytes（key 順・区切り固定）。
    let signature = key.sign(&serde_json::to_vec(&manifest).unwrap());
    let manifest = serde_json::json!({
        "schema": manifest["schema"],
        "kind": manifest["kind"],
        "id": manifest["id"],
        "version": manifest["version"],
        "requires": manifest["requires"],
        "capabilities": manifest["capabilities"],
        "files": manifest["files"],
        "key_id": manifest["key_id"],
        "signature": STANDARD.encode(signature.to_bytes()),
    });
    let path = directory.join("lapis-git.lapis");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("manifest.json", options).unwrap();
    zip.write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    zip.start_file("native/windows-x86_64.dll", options)
        .unwrap();
    zip.write_all(image).unwrap();
    zip.finish().unwrap();
    path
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
            Some(extension_runtime::supervisor::SupervisorStatus::Running {
                active,
                failed,
                ..
            }) => {
                assert!(failed.is_empty(), "git 拡張の起動に失敗: {failed:?}");
                assert!(
                    active.iter().any(|id| id == "lapis.git"),
                    "active: {active:?}"
                );
                break;
            }
            Some(extension_runtime::supervisor::SupervisorStatus::Stopped { reason }) => {
                panic!("拡張ホストが停止しました: {reason}")
            }
            _ => {}
        }
        assert!(Instant::now() < deadline, "git 拡張の起動がタイムアウト");
        std::thread::sleep(Duration::from_millis(50));
    }
    for capability in ["workspace.git.read", "workspace.git.write"] {
        let listed = host.extension_capabilities("lapis.git").ok()?;
        let entry = listed
            .capabilities
            .iter()
            .find(|entry| entry.id == capability)?;
        host.set_extension_capability(&client_api::HostExtensionSetCapabilityRequest {
            id: "lapis.git".to_owned(),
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
    use desktop_client::{ConversationRecord, ConversationRepository, ConversationState, Project};
    use editor_core::ConversationId;
    use workspace::WorkspaceError;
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
    let session = git_host_support::git_session(&host);
    let connection = session.backend();
    let environments = session.worktree_environments();
    let workspace = editor.workspace_id().unwrap().clone();
    let tree = connection.create_worktree(&workspace).unwrap().worktree_id;
    let path = connection.open_worktree(&workspace, &tree).unwrap();
    tasks
        .set_worktree(&mut editor, environments.as_ref(), Some(&tree))
        .unwrap();
    tasks
        .set_worktree(&mut editor, environments.as_ref(), None)
        .unwrap();
    assert_eq!(tasks.active_record().unwrap().parked_sources.len(), 1);
    repository
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(
        tasks
            .discard_worktree(&mut editor, environments.as_ref(), &tree)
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
            .discard_worktree(&mut editor, environments.as_ref(), &tree)
            .is_err()
    );
    assert!(path.is_dir());
    assert_eq!(tasks.active_record().unwrap().parked_sources.len(), 1);
    let restored = ConversationSession::new(repository.clone(), Default::default());
    assert_eq!(restored.active_record().unwrap().parked_sources.len(), 1);
    std::fs::remove_file(path.join("untracked.txt")).unwrap();
    // Worktree 内で稼働中の Terminal がある間は破棄できない。
    let mut terminal = TerminalSession::new(terminal_test_backend(&host));
    let terminal_id = terminal.start(&path, 80, 24).unwrap();
    assert!(
        tasks
            .discard_worktree(&mut editor, environments.as_ref(), &tree)
            .is_err()
    );
    assert!(path.is_dir());
    terminal.terminate(&terminal_id).unwrap();
    tasks
        .discard_worktree(&mut editor, environments.as_ref(), &tree)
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
    let session = git_host_support::git_session(&host);
    let connection = session.backend();
    let environments = session.worktree_environments();
    let trees = connection
        .worktrees(editor.workspace_id().unwrap())
        .unwrap();
    assert_eq!(trees.len(), 1);
    let tree = trees[0].worktree_id.clone();
    editor.open_path(primary.join("note.ts")).unwrap();
    editor.replace_range(0..4, "primary draft").unwrap();
    let primary_document = editor.active_document_id().cloned();
    let mut terminal = TerminalSession::new(terminal_test_backend(&host));
    let id = terminal.start(&primary, 80, 24).unwrap();
    tasks
        .capture(&mut editor, Default::default(), terminal.terminals())
        .unwrap();
    tasks
        .set_worktree(&mut editor, environments.as_ref(), Some(&tree))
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
            .set_worktree(&mut editor, environments.as_ref(), Some(&tree))
            .is_err()
    );
    assert_eq!(editor.workspace_root(), Some(sub.as_path()));
    tasks
        .switch_source(&mut editor, SourceRole::Primary)
        .unwrap();
    assert_eq!(editor.active_text().unwrap(), "worktree draft");
    tasks
        .set_worktree(&mut editor, environments.as_ref(), None)
        .unwrap();
    assert_eq!(editor.active_document_id(), primary_document.as_ref());
    assert_eq!(editor.active_text().unwrap(), "primary draft");
    assert_eq!(tasks.active_record().unwrap().terminals.len(), 1);
    let saved = tasks.active_record().unwrap().clone();
    assert!(
        tasks
            .discard_worktree(&mut editor, environments.as_ref(), &tree)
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
        terminal.refresh().unwrap();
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
        .set_worktree(&mut editor, environments.as_ref(), Some(&tree))
        .unwrap();
    assert_eq!(editor.active_document_id(), tree_document.as_ref());
    tasks
        .set_worktree(&mut editor, environments.as_ref(), Some(&tree))
        .unwrap();
    let original_tree = connection
        .worktrees(editor.workspace_id().unwrap())
        .unwrap()
        .remove(0)
        .worktree_id;
    tasks
        .set_worktree(&mut editor, environments.as_ref(), Some(&original_tree))
        .unwrap();
    assert_eq!(editor.workspace_root(), Some(primary.as_path()));
    assert_eq!(editor.active_text().unwrap(), "primary draft");
    tasks
        .set_worktree(&mut editor, environments.as_ref(), Some(&tree))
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
