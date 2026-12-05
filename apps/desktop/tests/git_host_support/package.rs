//! git 拡張 e2e の fixture（署名済み package）を組み立てる。

use std::io::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
pub(crate) use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer as _, SigningKey};
use sha2::Digest as _;

/// テスト用の署名鍵。リポジトリの鍵ではない。
pub(crate) const TEST_KEY_ID: &str = "snowfairy-git-e2e-test";

/// 実行環境に fixture があるか。無ければ実 git を実行せず None を返す。
///
/// extensions route は `LAPIS_REQUIRE_GIT_FIXTURE=1` を渡す。その環境で fixture が
/// 無い場合は失敗させ、route が緑でも実際には何も実行していない状態を防ぐ。
pub(crate) fn fixture() -> Option<(PathBuf, PathBuf)> {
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
pub(crate) fn write_git_package(directory: &Path, image: &[u8], key: &SigningKey) -> PathBuf {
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
