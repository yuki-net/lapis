//! git 拡張の end-to-end 検証 (#446 part 3)。
//!
//! 実際にビルドした native git 拡張（`git-extension-native` の cdylib）を署名済み package として
//!導入した Host を起動し、実 git repository を開いて、`git.*` event 経路
//! （拡張の `extension.event` → Host の再配信）で status が観測できることを確認する。
//!
//! extensions route（Windows）でだけ実行する。fixture が無い環境（host / desktop route）では
//! 実 git を実行せずに pass する。fixture は環境変数で渡す（リポジトリルートからの相対 path）:
//! - `LAPIS_GIT_EXTENSION_DLL`: `cargo build -p git-extension-native` の成果物
//! - `LAPIS_DEV_EXTENSION_HOST`: `cargo build -p extension-runtime --bin lapis-extension-host` の成果物

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use client_api::{
    EventBody, RequestBody, ResponseBody, WorkspaceOperation, WorkspaceOperationRequest,
    WorkspaceOperationResponse,
};
use ed25519_dalek::{Signer as _, SigningKey};
use host::BackendHost;
use sha2::Digest as _;

/// テスト用の署名鍵。リポジトリの鍵ではない。
const TEST_KEY_ID: &str = "lapis-git-e2e-test";

/// 実行環境に fixture があるか。無ければ実 git を実行せず pass する。
fn fixture() -> Option<(PathBuf, PathBuf)> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return None;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let resolve = |name: &str| {
        let value = std::env::var_os(name)?;
        let path = root.join(value);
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
            {"contract": "lapis.git", "minimum": "1.0.0", "maximum": "1.0.0"},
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

fn git(root: &Path, args: &[&str]) {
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

/// 拡張ホストが git 拡張を active にするまで待つ。
fn wait_for_git_extension(host: &BackendHost) {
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
                return;
            }
            Some(extension_runtime::supervisor::SupervisorStatus::Stopped { reason }) => {
                panic!("拡張ホストが停止しました: {reason}")
            }
            _ => {}
        }
        assert!(Instant::now() < deadline, "git 拡張の起動がタイムアウト");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn approve(host: &BackendHost, capability: &str) {
    let listed = host.extension_capabilities("lapis.git").unwrap();
    let capability_entry = listed
        .capabilities
        .iter()
        .find(|entry| entry.id == capability)
        .unwrap_or_else(|| panic!("能力が宣言されていません: {capability}"));
    assert!(
        capability_entry.supported,
        "git 能力はこの Host で提供される: {capability_entry:?}"
    );
    host.set_extension_capability(&client_api::HostExtensionSetCapabilityRequest {
        id: "lapis.git".to_owned(),
        manifest_digest: listed.manifest_digest.clone(),
        capability: capability.to_owned(),
        version: capability_entry.version.clone(),
        approved: true,
    })
    .unwrap();
}

#[test]
fn host_runs_git_extension_and_rebroadcasts_git_status_events() {
    let Some((dll, _worker)) = fixture() else {
        eprintln!(
            "skip: LAPIS_GIT_EXTENSION_DLL / LAPIS_DEV_EXTENSION_HOST が無いため実 git を実行しない"
        );
        return;
    };
    let image = std::fs::read(&dll).unwrap();
    assert!(
        image.len() <= 8 * 1024 * 1024,
        "native image が上限を超える"
    );

    // 実 git repository。
    let repo_dir = tempfile::tempdir().unwrap();
    let repo = repo_dir.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "lapis@example.invalid"]);
    git(&repo, &["config", "user.name", "Snowfairy Test"]);
    std::fs::write(repo.join("note.txt"), "base\n").unwrap();
    git(&repo, &["add", "note.txt"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    let repo = repo.canonicalize().unwrap();

    // Host の state directory。テスト用の信頼鍵を登録してから package を署名・導入する。
    let state = tempfile::tempdir().unwrap();
    let key = SigningKey::from_bytes(&[42; 32]);
    let extensions_dir = state.path().join("extensions");
    std::fs::create_dir_all(&extensions_dir).unwrap();
    std::fs::write(
        extensions_dir.join("trusted-keys.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "keys": { TEST_KEY_ID: STANDARD.encode(key.verifying_key().to_bytes()) },
        }))
        .unwrap(),
    )
    .unwrap();
    let package = write_git_package(state.path(), &image, &key);
    let installer =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    assert!(
        installer
            .install_extension(&package, true)
            .unwrap()
            .is_installed()
    );
    drop(installer);

    // 再起動で git 拡張が native 拡張として起動する。
    let host =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    wait_for_git_extension(&host);
    assert!(
        host.extension_startup_errors().is_empty(),
        "{:?}",
        host.extension_startup_errors()
    );

    let client = host.connect(&repo).unwrap();
    let workspace = client.workspace_id().clone();
    let events = client.subscribe().unwrap();
    let execute = |operation: WorkspaceOperation| {
        client.request(RequestBody::WorkspaceExecute(WorkspaceOperationRequest {
            workspace_id: workspace.clone(),
            operation,
        }))
    };

    // 能力の既定は未承認。読み取りもまだ承認していないので git 操作は拒否される。
    let denied = execute(WorkspaceOperation::GitRepositories).unwrap();
    assert!(
        matches!(&denied, ResponseBody::Error(error) if error.detail.as_deref().is_some_and(|detail| detail.contains("not approved"))),
        "未承認の間は git 操作を拒否する: {denied:?}"
    );

    // workspace.git.read を承認すると読み取り操作が動く。
    approve(&host, "workspace.git.read");
    let ResponseBody::WorkspaceExecute(WorkspaceOperationResponse::GitRepositories(repositories)) =
        execute(WorkspaceOperation::GitRepositories).unwrap()
    else {
        panic!("git_repositories が失敗しました")
    };
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0].id, "root");

    // status 操作の結果と、拡張が発行した extension.event 由来の git.* event を観測する。
    let ResponseBody::WorkspaceExecute(WorkspaceOperationResponse::RepositoryGitStatus {
        repository_id,
        status,
    }) = execute(WorkspaceOperation::RepositoryGitStatus {
        repository_id: "root".to_owned(),
    })
    .unwrap()
    else {
        panic!("repository_git_status が失敗しました")
    };
    assert_eq!(repository_id, "root");
    assert_eq!(status.branch, "main");
    assert!(status.files.is_empty());

    let mut saw_status_event = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !saw_status_event {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("git.status_changed event を待つ");
        if let EventBody::GitStatusChanged { repository, .. } = event.body {
            assert_eq!(repository.repository_id, "root");
            assert_eq!(repository.status.branch, "main");
            saw_status_event = true;
        }
    }

    //書き込み操作は workspace.git.write の承認が必要（承認済みコマンド実行）。
    let stage = || {
        execute(WorkspaceOperation::RepositoryGitAction {
            repository_id: "root".to_owned(),
            request: client_api::git::GitActionRequest {
                action: client_api::git::GitAction::Stage {
                    path: "note.txt".to_owned(),
                },
                expected_head: Some(status.head.clone()),
            },
        })
    };
    let denied = stage().unwrap();
    assert!(
        matches!(&denied, ResponseBody::Error(error) if error.detail.as_deref().is_some_and(|detail| detail.contains("not approved"))),
        "write 未承認の間は書き込み操作を拒否する: {denied:?}"
    );
    approve(&host, "workspace.git.write");
    let ResponseBody::WorkspaceExecute(WorkspaceOperationResponse::GitAction(_)) = stage().unwrap()
    else {
        panic!("git_action (stage) が失敗しました")
    };

    // working tree を変更すると、拡張の監視経由で再計算された status が git.* event で届く。
    std::fs::write(repo.join("note.txt"), "base\nchanged\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("変更後の git.status_changed event を待つ");
        if let EventBody::GitStatusChanged { repository, .. } = event.body
            && repository
                .status
                .files
                .iter()
                .any(|file| file.path == "note.txt")
        {
            assert!(repository.status.revision > status.revision);
            break;
        }
    }
}
