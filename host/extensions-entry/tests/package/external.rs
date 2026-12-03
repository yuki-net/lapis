use super::support::*;

#[test]
fn explicit_publisher_key_can_authorize_an_external_package() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let package = write_package(
        workspace.path(),
        "terminal.snowfairy",
        &manifest,
        &[("extension.wasm", b"\0asm")],
    );
    assert!(
        ExtensionLoader::repository()
            .unwrap()
            .install(&mut catalog, &package, true)
            .is_err()
    );
    let registry = format!(r#"{{"schema":1,"keys":{{"{KEY_ID}":"{}"}}}}"#, public_key());
    let loader = ExtensionLoader::repository_with_additional_keys(registry.as_bytes()).unwrap();
    assert!(
        loader
            .install(&mut catalog, &package, true)
            .unwrap()
            .is_installed()
    );
    assert!(
        loader
            .load_installed(&mut catalog, &id("dev.example.terminal"))
            .is_ok()
    );
}

#[test]
fn unsigned_packages_require_explicit_development_mode() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let mut manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    manifest.as_object_mut().unwrap().remove("key_id");
    manifest.as_object_mut().unwrap().remove("signature");
    let package = write_package(
        workspace.path(),
        "terminal.snowfairy",
        &manifest,
        &[("extension.wasm", b"\0asm")],
    );
    assert!(loader().install(&mut catalog, &package, true).is_err());
    let development = loader().allow_unsigned_local_development();
    assert!(
        development
            .refresh_development_bundled(&mut catalog, &package, true)
            .is_err()
    );
    assert!(
        development
            .install(&mut catalog, &package, true)
            .unwrap()
            .is_installed()
    );
    assert!(
        development
            .load_installed(&mut catalog, &id("dev.example.terminal"))
            .is_ok()
    );
    assert!(
        loader()
            .load_installed(&mut catalog, &id("dev.example.terminal"))
            .is_err()
    );
    manifest["key_id"] = json!(KEY_ID);
    manifest["signature"] = json!("AA==");
    let signed = write_package(
        workspace.path(),
        "bad-signature.snowfairy",
        &manifest,
        &[("extension.wasm", b"\0asm")],
    );
    assert!(development.install(&mut catalog, &signed, true).is_err());
}

#[test]
fn independent_source_directory_can_be_packaged_and_installed() {
    let workspace = tempfile::tempdir().unwrap();
    let source = workspace.path().join("external-extension");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("data.json"), br#"{"message":"hello"}"#).unwrap();
    std::fs::write(
        source.join("extension.json"),
        serde_json::to_vec(&json!({
            "id": "dev.example.external", "version": "0.1.0",
            "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
            "files": ["data.json"]
        }))
        .unwrap(),
    )
    .unwrap();
    let output = workspace.path().join("external.snowfairy");
    let seed_file = workspace.path().join("test-seed");
    std::fs::write(&seed_file, SEED).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = std::process::Command::new("python");
    command
        .current_dir(root)
        .args(["-m", "tools.extensions.package"])
        .arg(&source)
        .arg(&output)
        .arg("--seed-file")
        .arg(&seed_file)
        .arg("--key-id")
        .arg(KEY_ID);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    assert!(command.status().unwrap().success());
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let loader = loader();
    assert!(
        loader
            .install(&mut catalog, &output, true)
            .unwrap()
            .is_installed()
    );
    let verified = loader
        .load_installed(&mut catalog, &id("dev.example.external"))
        .unwrap();
    assert_eq!(verified.files["data.json"], br#"{"message":"hello"}"#);
}

/// CI が別 workspace の Wasm と worker をビルドした後に実行する。
#[test]
#[ignore = "外部 workspace の Wasm と拡張ホストの事前ビルドが必要"]
fn independent_component_is_packaged_installed_and_activated() {
    use base64::Engine as _;
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let component = std::fs::read(
        root.join("target/external-extension/wasm32-wasip2/debug/example_snowfairy_extension.wasm"),
    )
    .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let source = workspace.path().join("external");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("extension.wasm"), &component).unwrap();
    std::fs::write(
        source.join("extension.json"),
        serde_json::to_vec(&json!({
            "id": "dev.example.external", "version": "0.1.0",
            "requires": [
                {"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"},
                {"contract": "snowfairy.extension.lifecycle", "minimum": "1.0.0", "maximum": "1.0.0"},
                {"contract": "snowfairy.extension.dispatch", "minimum": "1.0.0", "maximum": "1.0.0"}
            ],
            "files": ["extension.wasm"]
        }))
        .unwrap(),
    )
    .unwrap();
    let seed_file = workspace.path().join("seed");
    std::fs::write(&seed_file, SEED).unwrap();
    let archive = workspace.path().join("external.snowfairy");
    assert!(
        Command::new("python")
            .current_dir(&root)
            .args(["-m", "tools.extensions.package"])
            .arg(&source)
            .arg(&archive)
            .arg("--seed-file")
            .arg(seed_file)
            .args(["--key-id", KEY_ID])
            .status()
            .unwrap()
            .success()
    );
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let mut contracts = HostContracts::current();
    contracts.add_version(
        ContractId::try_new("snowfairy.extension.lifecycle").unwrap(),
        semver::Version::new(1, 0, 0),
    );
    contracts.add_version(
        ContractId::try_new("snowfairy.extension.dispatch").unwrap(),
        semver::Version::new(1, 0, 0),
    );
    let loader = ExtensionLoader::new(trusted_keys(), contracts);
    loader.install(&mut catalog, &archive, true).unwrap();
    let verified = loader
        .load_installed(&mut catalog, &id("dev.example.external"))
        .unwrap();
    assert_eq!(verified.files["extension.wasm"], component);

    let executable = root.join("target/debug").join(format!(
        "lapis-extension-host{}",
        std::env::consts::EXE_SUFFIX
    ));
    let mut command = Command::new(executable);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut worker = command.spawn().unwrap();
    let mut input = worker.stdin.take().unwrap();
    for request in [
        json!({"command": "activate", "id": "dev.example.external", "component": base64::engine::general_purpose::STANDARD.encode(&verified.files["extension.wasm"]), "require_dispatch": true}),
        json!({"command": "dispatch", "id": "dev.example.external", "operation": "echo", "payload": "hello", "context": {"session":"session-1", "workspace":"workspace-1"}}),
        json!({"command": "deactivate", "id": "dev.example.external"}),
        json!({"command": "shutdown"}),
    ] {
        writeln!(input, "{request}").unwrap();
    }
    drop(input);
    let output = worker.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let responses: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), 4);
    assert!(
        responses.iter().all(|response| response["ok"] == true),
        "{responses:?}"
    );
    assert_eq!(responses[1]["result"], "hello");
}
