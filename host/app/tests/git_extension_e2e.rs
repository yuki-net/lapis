//! git 拡張の end-to-end 検証 (#491)。
//!
//! 実際にビルドした native git 拡張（`git-extension-native` の cdylib）を署名済み package として
//! 導入した Host を起動し、実 git repository を開いて、汎用の `host.extensions.dispatch` と
//! `extension.event` だけで status が観測できることを確認する。本体の wire 契約には
//! Git 固有の操作・イベントは存在しない。
//!
//! extensions route（Windows）でだけ実行する。fixture が無い環境（host / desktop route）では
//! 実 git を実行せずに pass する。fixture は環境変数で渡す（リポジトリルートからの相対 path）:
//! - `LAPIS_GIT_EXTENSION_DLL`: `cargo build -p ext-git-native` の成果物
//! - `LAPIS_DEV_EXTENSION_HOST`: `cargo build -p host-extension-runtime --bin lapis-extension-host` の成果物
//!
//! extensions route は `LAPIS_REQUIRE_GIT_FIXTURE=1` を渡す。この環境変数があるときに
//! fixture が無ければ失敗するため、route の緑は e2e を実行したことを意味する。

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signer as _, SigningKey};
use host_app::BackendHost;
use protocol_wire::{EventBody, HostExtensionDispatchRequest};
use serde_json::{Value, json};
use sha2::Digest as _;

/// テスト用の署名鍵。リポジトリの鍵ではない。
const TEST_KEY_ID: &str = "snowfairy-git-e2e-test";

/// 実行環境に fixture があるか。無ければ実 git を実行せず pass する。
///
/// extensions route は `LAPIS_REQUIRE_GIT_FIXTURE=1` を渡す。その環境で fixture が
/// 無い場合は失敗させ、route が緑でも実際には何も実行していない状態を防ぐ。
fn fixture() -> Option<(PathBuf, PathBuf)> {
    let resolved = resolve_fixture();
    if resolved.is_none() {
        assert!(
            std::env::var_os("LAPIS_REQUIRE_GIT_FIXTURE").is_none(),
            "git 拡張の e2e fixture がありません: LAPIS_GIT_EXTENSION_DLL / LAPIS_DEV_EXTENSION_HOST"
        );
        eprintln!("git 拡張の e2e fixture が無いため、この環境では実 git を実行しません");
    }
    resolved
}

fn resolve_fixture() -> Option<(PathBuf, PathBuf)> {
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
        "id": "snowfairy.git",
        "version": "1.0.0",
        "requires": [
            {"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "snowfairy.extension.lifecycle", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "snowfairy.extension.dispatch", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "snowfairy.extension.native-abi", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": "snowfairy.extension.paths", "minimum": "1.0.0", "maximum": "1.0.0"},
        ],
        "capabilities": [
            {"id": "workspace.git.read", "version": "1.0.0"},
            {"id": "workspace.git.write", "version": "1.0.0"},
        ],
        "dispatch": {
            "default": "workspace.git.write",
            "operations": {
                "git.v1.repositories": "workspace.git.read",
                "git.v1.status": "workspace.git.read",
                "git.v1.diff": "workspace.git.read",
                "git.v1.worktrees": "workspace.git.read",
                "git.v1.worktree": "workspace.git.read",
                "git.v1.action": "workspace.git.write",
                "git.v1.create_worktree": "workspace.git.write",
                "git.v1.import_file": "workspace.git.write",
                "git.v1.discard_worktree": "workspace.git.write",
                "host.path.v1.resolve": "workspace.git.read"
            },
            "payload_capabilities": [
                {
                    "operation": "git.v1.action",
                    "pointer": "/request/action/action",
                    "values": ["diff", "history", "branches", "stashes"],
                    "capability": "workspace.git.read"
                }
            ],
            "resource_fields": {"git.v1.discard_worktree": "worktree_id"}
        },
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
        "dispatch": manifest["dispatch"],
        "files": manifest["files"],
        "key_id": manifest["key_id"],
        "signature": STANDARD.encode(signature.to_bytes()),
    });
    let path = directory.join("snowfairy-git.snowfairy");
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
                return;
            }
            Some(host_extension_runtime::supervisor::SupervisorStatus::Stopped { reason }) => {
                panic!("拡張ホストが停止しました: {reason}")
            }
            _ => {}
        }
        assert!(Instant::now() < deadline, "git 拡張の起動がタイムアウト");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn approve(host: &BackendHost, capability: &str) {
    let listed = host.extension_capabilities("snowfairy.git").unwrap();
    let capability_entry = listed
        .capabilities
        .iter()
        .find(|entry| entry.id == capability)
        .unwrap_or_else(|| panic!("能力が宣言されていません: {capability}"));
    assert!(
        capability_entry.supported,
        "git 能力はこの Host で提供される: {capability_entry:?}"
    );
    host.set_extension_capability(&protocol_wire::HostExtensionSetCapabilityRequest {
        id: "snowfairy.git".to_owned(),
        manifest_digest: listed.manifest_digest.clone(),
        capability: capability.to_owned(),
        version: capability_entry.version.clone(),
        approved: true,
    })
    .unwrap();
}

/// 署名済み git 拡張を導入し、起動して active になるまで待つ Host を作る。
fn installed_git_host(dll: &Path) -> (tempfile::TempDir, BackendHost) {
    let image = std::fs::read(dll).unwrap();
    assert!(
        image.len() <= 8 * 1024 * 1024,
        "native image が上限を超える"
    );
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
    let outcome = installer.install_extension(&package, true).unwrap();
    assert!(outcome.is_installed(), "install outcome: {outcome:?}");
    drop(installer);
    let host =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    wait_for_git_extension(&host);
    assert!(
        host.extension_startup_errors().is_empty(),
        "{:?}",
        host.extension_startup_errors()
    );
    (state, host)
}

#[test]
fn host_runs_git_extension_and_delivers_generic_events() {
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
    git(
        &repo,
        &["config", "user.email", "snowfairy@example.invalid"],
    );
    git(&repo, &["config", "user.name", "Snowfairy Test"]);
    std::fs::write(repo.join("note.txt"), "base\n").unwrap();
    git(&repo, &["add", "note.txt"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    let repo = repo.canonicalize().unwrap();

    // 再起動で git 拡張が native 拡張として起動する。
    let (_state, host) = installed_git_host(&dll);

    let client = host.connect(&repo).unwrap();
    let workspace = client.workspace_id().clone();
    let events = client.subscribe().unwrap();
    let backend: host_app::BackendClient = host.clone().into();
    let dispatch = |operation: &str, payload: Value| {
        backend.dispatch_extension(
            workspace.clone(),
            HostExtensionDispatchRequest {
                id: "snowfairy.git".to_owned(),
                operation: operation.to_owned(),
                payload: payload.to_string(),
            },
        )
    };
    let call = |operation: &str, payload: Value| -> Result<Value, String> {
        dispatch(operation, payload)
            .map_err(|error| error.to_string())
            .and_then(|response| {
                serde_json::from_str(&response.result).map_err(|error| error.to_string())
            })
    };

    // 能力の既定は未承認。読み取りもまだ承認していないので git 操作は拒否される。
    assert!(
        dispatch("git.v1.repositories", json!({})).is_err(),
        "未承認の間は git 操作を拒否する"
    );

    // workspace.git.read を承認すると読み取り操作が動く。
    approve(&host, "workspace.git.read");
    let repositories = call("git.v1.repositories", json!({})).unwrap();
    let repositories = repositories["repositories"].as_array().unwrap();
    assert_eq!(repositories.len(), 1);
    assert_eq!(repositories[0]["id"], "root");

    // status 操作の結果と、拡張が発行した extension.event を観測する。
    let status = call("git.v1.status", json!({ "repository_id": "root" })).unwrap();
    let status = &status["snapshot"];
    assert_eq!(status["branch"], "main");
    assert_eq!(status["files"].as_array().unwrap().len(), 0);
    let head = status["head"].as_str().unwrap().to_owned();

    // Client が payload に root / workspace_id を偽装しても、Host は Session の
    // Workspace の値で上書きする。
    let other = repo_dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "other"]);
    git(
        &other,
        &["config", "user.email", "snowfairy@example.invalid"],
    );
    git(&other, &["config", "user.name", "Snowfairy Test"]);
    std::fs::write(other.join("secret.txt"), "secret\n").unwrap();
    git(&other, &["add", "secret.txt"]);
    git(&other, &["commit", "-q", "-m", "other"]);
    let spoof = call(
        "git.v1.status",
        json!({
            "repository_id": "root",
            "root": other.canonicalize().unwrap().to_string_lossy(),
            "workspace_id": "forged",
        }),
    )
    .unwrap();
    assert_eq!(spoof["snapshot"]["branch"], "main");
    assert_eq!(spoof["snapshot"]["workspace_id"], workspace.as_str());

    let mut saw_status_event = false;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !saw_status_event {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("git.status_changed event を待つ");
        if let EventBody::ExtensionEvent {
            extension_id,
            topic,
            payload,
            ..
        } = event.body
            && extension_id == "snowfairy.git"
            && topic == "git.status_changed"
        {
            let repository = payload.as_value();
            assert_eq!(repository["repository_id"], "root");
            assert_eq!(repository["status"]["branch"], "main");
            saw_status_event = true;
        }
    }

    // 書き込み操作は workspace.git.write の承認が必要（承認済みコマンド実行）。
    let stage = || {
        call(
            "git.v1.action",
            json!({
                "repository_id": "root",
                "request": {
                    "action": { "action": "stage", "path": "note.txt" },
                    "expected_head": head,
                },
            }),
        )
    };
    assert!(stage().is_err(), "write 未承認の間は書き込み操作を拒否する");
    approve(&host, "workspace.git.write");
    assert!(stage().is_ok(), "承認後は stage が動く");

    // working tree を変更すると、拡張の監視経由で再計算された status が event で届く。
    std::fs::write(repo.join("note.txt"), "base\nchanged\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("変更後の git.status_changed event を待つ");
        if let EventBody::ExtensionEvent {
            extension_id,
            topic,
            payload,
            ..
        } = event.body
            && extension_id == "snowfairy.git"
            && topic == "git.status_changed"
            && payload.as_value()["status"]["files"]
                .as_array()
                .is_some_and(|files| files.iter().any(|file| file["path"] == "note.txt"))
        {
            assert!(
                payload.as_value()["status"]["revision"]
                    .as_u64()
                    .unwrap_or(0)
                    > status["revision"].as_u64().unwrap_or(0)
            );
            break;
        }
    }
    let _ = workspace;
}

#[test]
fn discard_worktree_needs_only_write_capability() {
    let Some((dll, _worker)) = fixture() else {
        eprintln!(
            "skip: LAPIS_GIT_EXTENSION_DLL / LAPIS_DEV_EXTENSION_HOST が無いため実 git を実行しない"
        );
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        &["config", "user.email", "snowfairy@example.invalid"],
    );
    git(&repo, &["config", "user.name", "Snowfairy Test"]);
    std::fs::write(repo.join("note.txt"), "base\n").unwrap();
    git(&repo, &["add", "note.txt"]);
    git(&repo, &["commit", "-q", "-m", "initial"]);
    let repo = repo.canonicalize().unwrap();

    let (_state, host) = installed_git_host(&dll);
    // write だけを承認する。破棄前の path 解決は Host 内部で行うため read は不要。
    approve(&host, "workspace.git.write");
    let client = host.connect(&repo).unwrap();
    let workspace = client.workspace_id().clone();
    let backend: host_app::BackendClient = host.clone().into();
    let dispatch = |operation: &str, payload: Value| {
        backend.dispatch_extension(
            workspace.clone(),
            HostExtensionDispatchRequest {
                id: "snowfairy.git".to_owned(),
                operation: operation.to_owned(),
                payload: payload.to_string(),
            },
        )
    };
    let created = dispatch("git.v1.create_worktree", json!({})).unwrap();
    let created: Value = serde_json::from_str(&created.result).unwrap();
    let worktree_id = created["worktree"]["worktree_id"]
        .as_str()
        .unwrap()
        .to_owned();

    assert!(
        dispatch(
            "git.v1.discard_worktree",
            json!({ "worktree_id": worktree_id })
        )
        .is_ok(),
        "workspace.git.write だけで worktree を破棄できる"
    );
}
