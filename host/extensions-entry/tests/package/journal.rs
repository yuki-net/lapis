use super::support::*;

#[test]
fn a_package_with_a_duplicate_member_name_is_rejected() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let manifest = extension_manifest(
        "dev.example.duplicate",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    // `zip` の writer は同名 member を書けないため、central directory を直接組んで
    // 同名 member を持つ zip を作る。
    let path = workspace.path().join("duplicate.snowfairy");
    write_duplicate_member_package(&path, &manifest, files);

    let error = loader().install(&mut catalog, &path, true).unwrap_err();
    assert!(matches!(error, PackageError::Malformed(_)), "{error:?}");
    assert_eq!(catalog.entries().count(), 0);
}

/// 同名 member を 2 つ持つ zip を、最小の ZIP 構造で組み立てる。
///
/// `zip` crate の writer は同名を拒否するため、central directory と local header を
/// 手で書き、`ZipArchive::has_duplicate_names` が真になる入力を作る。
fn write_duplicate_member_package(path: &Path, manifest: &Value, files: &[(&str, &[u8])]) {
    fn local_header(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        header.extend_from_slice(&20u16.to_le_bytes()); // version needed
        header.extend_from_slice(&0u16.to_le_bytes()); // flags
        header.extend_from_slice(&0u16.to_le_bytes()); // stored
        header.extend_from_slice(&0u16.to_le_bytes()); // time
        header.extend_from_slice(&0u16.to_le_bytes()); // date
        header.extend_from_slice(&[0u8; 4]); // crc32 (未検証)
        header.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        header.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        header.extend_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes()); // extra len
        header.extend_from_slice(name.as_bytes());
        header.extend_from_slice(bytes);
        header
    }
    fn central_header(name: &str, bytes: &[u8], offset: u32) -> Vec<u8> {
        let mut header = Vec::new();
        header.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        header.extend_from_slice(&20u16.to_le_bytes()); // version made by
        header.extend_from_slice(&20u16.to_le_bytes()); // version needed
        header.extend_from_slice(&0u16.to_le_bytes()); // flags
        header.extend_from_slice(&0u16.to_le_bytes()); // stored
        header.extend_from_slice(&0u16.to_le_bytes()); // time
        header.extend_from_slice(&0u16.to_le_bytes()); // date
        header.extend_from_slice(&[0u8; 4]); // crc32
        header.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        header.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        header.extend_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(&0u16.to_le_bytes()); // extra
        header.extend_from_slice(&0u16.to_le_bytes()); // comment
        header.extend_from_slice(&0u16.to_le_bytes()); // disk
        header.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        header.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        header.extend_from_slice(&offset.to_le_bytes());
        header.extend_from_slice(name.as_bytes());
        header
    }

    let mut body = Vec::new();
    let mut central = Vec::new();
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    entries.push((
        MANIFEST_NAME.to_owned(),
        serde_json::to_vec(manifest).unwrap(),
    ));
    for (name, bytes) in files {
        entries.push(((*name).to_owned(), bytes.to_vec()));
    }
    // 最後の file を 2 回入れる。
    let duplicated = entries.last().unwrap().clone();
    entries.push(duplicated);
    for (name, bytes) in &entries {
        let offset = body.len() as u32;
        body.extend_from_slice(&local_header(name, bytes));
        central.extend_from_slice(&central_header(name, bytes, offset));
    }
    let mut zip = body;
    let central_offset = zip.len() as u32;
    zip.extend_from_slice(&central);
    zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // disk
    zip.extend_from_slice(&0u16.to_le_bytes()); // cd disk
    zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    zip.extend_from_slice(&(central.len() as u32).to_le_bytes());
    zip.extend_from_slice(&central_offset.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes()); // comment len
    std::fs::write(path, zip).unwrap();
}

#[test]
fn an_interrupted_install_right_after_the_catalog_write_restores_the_old_version() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let loader = loader();
    let old: &[(&str, &[u8])] = &[("extension.wasm", b"old")];
    let old_manifest = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        old,
        |_| {},
    );
    let package = write_package(workspace.path(), "old.snowfairy", &old_manifest, old);
    loader.install(&mut catalog, &package, true).unwrap();

    // 新版を目録へ書き、退避の前に落ちた状態を再現する。
    let mut journal_catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    journal_catalog
        .register(ExtensionEntry::new(
            id("dev.example.terminal"),
            ExtensionVersion::parse("0.3.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    let root = journal_catalog.root().to_path_buf();
    std::fs::write(
        root.join("journal.json"),
        serde_json::to_vec(&json!({
            "schema": 1,
            "pending": [{
                "id": "dev.example.terminal",
                "operation": "install",
                "phase": "catalog_written",
                "target_existed": true,
                "previous": {
                    "id": "dev.example.terminal",
                    "version": "0.2.0",
                    "installed": true,
                    "enabled": true,
                    "incompatible": false,
                },
            }],
        }))
        .unwrap(),
    )
    .unwrap();
    drop(journal_catalog);

    let mut recovered = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    host_extensions_entry::recover_pending_installs(&mut recovered).unwrap();
    let entry = recovered.get(&id("dev.example.terminal")).unwrap();
    assert_eq!(entry.version, ExtensionVersion::parse("0.2.0").unwrap());
    assert!(entry.state.is_installed());
    assert_eq!(
        std::fs::read(
            recovered
                .installed_directory(&id("dev.example.terminal"))
                .unwrap()
                .join("extension.wasm")
        )
        .unwrap(),
        b"old",
        "退避前の中断でも、目録と実体を旧版で揃える"
    );
}

#[test]
fn a_legacy_journal_without_a_phase_is_not_silently_ignored() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    std::fs::create_dir_all(catalog.root()).unwrap();
    // 段階を持たない記録は解釈できない。黙って捨てずに失敗させる。
    std::fs::write(
        catalog.root().join("journal.json"),
        br#"{"schema":1,"pending":[{"id":"dev.example.x","previous":null}]}"#,
    )
    .unwrap();
    assert!(host_extensions_entry::recover_pending_installs(&mut catalog).is_err());
}

#[test]
fn a_failed_catalog_write_keeps_the_previous_install_intact() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let loader = loader();
    let old: &[(&str, &[u8])] = &[("extension.wasm", b"old")];
    let manifest = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        old,
        |_| {},
    );
    let package = write_package(workspace.path(), "old.snowfairy", &manifest, old);
    loader.install(&mut catalog, &package, true).unwrap();

    // 目録の書き込みを失敗させる。データの置き場所を file で塞ぐと、登録は配置を
    // 用意できずに失敗する。
    let data = catalog.data_directory(&id("dev.example.terminal")).unwrap();
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::write(&data, b"blocked").unwrap();

    let new: &[(&str, &[u8])] = &[("extension.wasm", b"new")];
    let upgraded = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        new,
        |manifest| manifest["version"] = json!("0.3.0"),
    );
    let package = write_package(workspace.path(), "new.snowfairy", &upgraded, new);
    assert!(loader.install(&mut catalog, &package, true).is_err());

    // 動いている版の宣言と実体はそのまま。書きかけの実体も残さない。
    let entry = catalog.get(&id("dev.example.terminal")).unwrap();
    assert!(entry.state.is_installed());
    assert_eq!(entry.version, ExtensionVersion::parse("0.2.0").unwrap());
    let installed = catalog
        .installed_directory(&id("dev.example.terminal"))
        .unwrap();
    assert_eq!(
        std::fs::read(installed.join("extension.wasm")).unwrap(),
        b"old"
    );
    let staging: Vec<_> = std::fs::read_dir(workspace.path().join("extensions").join("installed"))
        .unwrap()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".staging-"))
        .collect();
    assert!(staging.is_empty(), "書きかけの実体を残さない");
}

#[test]
fn an_interrupted_install_is_recovered_before_the_catalog_is_published() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    // 目録だけが「導入済み」へ進み、実体を置く前に落ちた状態を作る。
    catalog
        .register(ExtensionEntry::new(
            id("dev.example.partial"),
            ExtensionVersion::parse("0.1.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    let root = catalog.root().to_path_buf();
    std::fs::write(
        root.join("journal.json"),
        serde_json::to_vec(&json!({
            "schema": 1,
            "pending": [{
                "id": "dev.example.partial",
                "operation": "install",
                "phase": "catalog_written",
                "previous": null,
            }],
        }))
        .unwrap(),
    )
    .unwrap();
    drop(catalog);

    // 起動時の回復が、実体の無い「導入済み」を宣言として配らない。
    let mut reopened = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    host_extensions_entry::recover_pending_installs(&mut reopened).unwrap();
    assert!(reopened.get(&id("dev.example.partial")).is_none());
    assert!(!root.join("journal.json").exists());
}

#[test]
fn removing_a_package_keeps_the_files_when_the_catalog_write_fails() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "terminal.snowfairy", &manifest, files);
    let loader = loader();
    loader.install(&mut catalog, &package, true).unwrap();

    // 目録の書き込みを失敗させる。`data` を file で塞ぐと配置の用意に失敗する。
    let data = catalog.data_directory(&id("dev.example.terminal")).unwrap();
    std::fs::remove_dir_all(&data).unwrap();
    std::fs::write(&data, b"blocked").unwrap();

    assert!(
        loader
            .remove(&mut catalog, &id("dev.example.terminal"))
            .is_err()
    );
    // 実体を失わない。
    let installed = catalog
        .installed_directory(&id("dev.example.terminal"))
        .unwrap();
    assert_eq!(
        std::fs::read(installed.join("extension.wasm")).unwrap(),
        b"\0asm"
    );
    assert!(
        catalog
            .get(&id("dev.example.terminal"))
            .unwrap()
            .state
            .is_installed()
    );
}

#[test]
fn a_removal_interrupted_before_the_catalog_write_restores_the_files() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "terminal.snowfairy", &manifest, files);
    let loader = loader();
    loader.install(&mut catalog, &package, true).unwrap();

    // 実体を退避した直後、目録を書く前に落ちた状態を作る。
    let installed = catalog
        .installed_directory(&id("dev.example.terminal"))
        .unwrap();
    let backup = workspace
        .path()
        .join("extensions")
        .join(".swap")
        .join("dev.example.terminal");
    std::fs::create_dir_all(backup.parent().unwrap()).unwrap();
    std::fs::rename(&installed, &backup).unwrap();
    std::fs::write(
        workspace.path().join("extensions").join("journal.json"),
        serde_json::to_vec(&json!({
            "schema": 1,
            "pending": [{
                "id": "dev.example.terminal",
                "operation": "remove",
                "phase": "backed_up",
                "previous": {
                    "id": "dev.example.terminal",
                    "version": "0.2.0",
                    "installed": true,
                    "enabled": true,
                    "incompatible": false,
                },
            }],
        }))
        .unwrap(),
    )
    .unwrap();
    drop(catalog);

    let mut recovered = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    host_extensions_entry::recover_pending_installs(&mut recovered).unwrap();
    let entry = recovered.get(&id("dev.example.terminal")).unwrap();
    assert!(entry.state.is_installed(), "除去の中断は宣言を戻す");
    assert_eq!(
        std::fs::read(
            recovered
                .installed_directory(&id("dev.example.terminal"))
                .unwrap()
                .join("extension.wasm")
        )
        .unwrap(),
        b"\0asm",
        "退避した実体を戻す"
    );
    assert!(!backup.exists());
}
