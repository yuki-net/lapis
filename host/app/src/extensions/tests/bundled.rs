use super::support::*;

#[test]
fn a_bundled_policy_install_marks_the_list_entry_bundled_but_an_explicit_install_does_not() {
    use sha2::Digest as _;
    use std::io::Write as _;

    let write_bundled_package = |directory: &std::path::Path, id: &str| {
        let data = b"{}";
        let manifest = serde_json::json!({
            "schema": 1, "kind": "extension", "id": id, "version": "1.0.0", "bundled": true,
            "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
            "files": [{"path": "data.json", "sha256": format!("{:x}", sha2::Sha256::digest(data))}]
        });
        let file = std::fs::File::create(directory.join(format!("{id}.snowfairy"))).unwrap();
        let mut archive = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("manifest.json", options).unwrap();
        archive
            .write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        archive.start_file("data.json", options).unwrap();
        archive.write_all(data).unwrap();
        archive.finish().unwrap();
        directory.join(format!("{id}.snowfairy"))
    };

    // 同梱経路で導入した package は bundled として宣言される。
    let state = tempfile::tempdir().unwrap();
    let bundled_dir = tempfile::tempdir().unwrap();
    let package = write_bundled_package(bundled_dir.path(), "dev.example.bundled");
    let host = HostExtensions::load_with_development(Some(state.path()), true);
    host.install_bundled(bundled_dir.path()).unwrap();
    let list = host.list().unwrap();
    assert!(
        list.extensions
            .iter()
            .any(|extension| extension.id == "dev.example.bundled" && extension.bundled)
    );

    // 同じ package を明示的に導入しても bundled にはならない。
    let state = tempfile::tempdir().unwrap();
    let host = HostExtensions::load_with_development(Some(state.path()), true);
    host.install(&package, true).unwrap();
    let list = host.list().unwrap();
    assert!(
        list.extensions
            .iter()
            .any(|extension| extension.id == "dev.example.bundled" && !extension.bundled)
    );
}

#[test]
fn bundled_language_is_loaded_once_and_respects_user_disable() {
    use base64::Engine as _;

    let state = tempfile::tempdir().unwrap();
    let bundled = tempfile::tempdir().unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = state.path().join("language-ja-source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("extension.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": "snowfairy.language.ja", "version": "1.0.0",
            "requires": [
                {"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"},
                {"contract": "snowfairy.extension.contributions", "minimum": "1.0.0", "maximum": "1.0.0"}
            ],
            "files": ["contributions.json"]
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        source.join("contributions.json"),
        serde_json::to_vec(&serde_json::json!({
            "schema": 1,
            "translations": [{
                "target": "snowfairy.core",
                "locale": "ja-JP",
                "messages": {"title": "タイトル"}
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    let seed = [23u8; 32];
    let seed_file = state.path().join("test-seed");
    std::fs::write(&seed_file, seed).unwrap();
    let keys = state.path().join("extensions");
    std::fs::create_dir_all(&keys).unwrap();
    let public = ed25519_dalek::SigningKey::from_bytes(&seed)
        .verifying_key()
        .to_bytes();
    std::fs::write(keys.join("trusted-keys.json"), serde_json::to_vec(&serde_json::json!({
        "schema": 1, "keys": {"test-publisher": base64::engine::general_purpose::STANDARD.encode(public)}
    })).unwrap()).unwrap();
    let mut command = std::process::Command::new("python");
    command
        .current_dir(&root)
        .args(["-m", "tools.extensions.package"])
        .arg(&source)
        .arg(bundled.path().join("language.snowfairy"))
        .arg("--seed-file")
        .arg(seed_file)
        .args(["--key-id", "test-publisher"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    assert!(command.status().unwrap().success());
    let host = HostExtensions::load(Some(state.path()));
    host.install_bundled(bundled.path()).unwrap();
    let (_, contributions, _, _, failures, _) = host.startup_components();
    assert!(failures.is_empty(), "{failures:?}");
    assert!(contributions.iter().any(|item| {
        item.payload.extension_id == "snowfairy.language.ja"
            && item
                .payload
                .declaration
                .translations
                .iter()
                .any(|translation| {
                    translation.target == "snowfairy.core" && translation.locale == "ja-JP"
                })
    }));
    host.set_enabled("snowfairy.language.ja", false).unwrap();
    host.install_bundled(bundled.path()).unwrap();
    assert!(!host.list().unwrap().extensions[0].enabled);
    assert!(host.startup_components().1.is_empty());
}
