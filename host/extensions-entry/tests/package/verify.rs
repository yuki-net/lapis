use super::support::*;

#[test]
fn an_extension_package_is_verified_extracted_and_declared() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "terminal.snowfairy", &manifest, files);

    let outcome = loader()
        .install(&mut catalog, &package, true)
        .expect("signed and compatible");
    assert_eq!(
        outcome,
        InstallOutcome::Installed {
            id: id("dev.example.terminal"),
            version: ExtensionVersion::parse("0.2.0").unwrap(),
            enabled: true,
        }
    );
    assert!(outcome.is_installed());

    // 宣言は目録の状態を写す。
    let entry = catalog.get(&id("dev.example.terminal")).unwrap().clone();
    assert!(entry.state.is_installed());
    assert!(entry.state.is_enabled());
    assert!(!entry.state.is_incompatible());

    // 実体は導入済みの置き場所へ展開し、拡張データの置き場所も用意する。
    let installed = catalog
        .installed_directory(&id("dev.example.terminal"))
        .unwrap();
    assert_eq!(
        std::fs::read(installed.join("extension.wasm")).unwrap(),
        b"\0asm"
    );
    let installed_manifest: Value =
        serde_json::from_slice(&std::fs::read(installed.join(MANIFEST_NAME)).unwrap()).unwrap();
    assert_eq!(installed_manifest, manifest);
    let verified = loader()
        .load_installed(&mut catalog, &id("dev.example.terminal"))
        .unwrap();
    assert_eq!(verified.files["extension.wasm"], b"\0asm");
    assert!(
        catalog
            .data_directory(&id("dev.example.terminal"))
            .unwrap()
            .is_dir()
    );

    // 再起動しても同じ宣言を読める。
    let reopened = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    assert_eq!(reopened.entries().next().unwrap(), &entry);
}

#[test]
fn installed_package_is_rechecked_before_use() {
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
    let loader = loader();
    loader.install(&mut catalog, &package, true).unwrap();
    let directory = catalog
        .installed_directory(&id("dev.example.terminal"))
        .unwrap();
    std::fs::write(directory.join("extension.wasm"), b"tampered").unwrap();
    assert!(
        loader
            .load_installed(&mut catalog, &id("dev.example.terminal"))
            .is_err()
    );
    std::fs::write(directory.join("extension.wasm"), b"\0asm").unwrap();
    let mut tampered = manifest;
    tampered["version"] = json!("1.0.0");
    std::fs::write(
        directory.join(MANIFEST_NAME),
        serde_json::to_vec(&tampered).unwrap(),
    )
    .unwrap();
    assert!(
        loader
            .load_installed(&mut catalog, &id("dev.example.terminal"))
            .is_err()
    );
    std::fs::remove_file(directory.join(MANIFEST_NAME)).unwrap();
    assert!(
        loader
            .load_installed(&mut catalog, &id("dev.example.terminal"))
            .is_err()
    );
}

#[test]
fn installed_package_must_match_catalog_and_current_contracts() {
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
    loader().install(&mut catalog, &package, true).unwrap();
    let id = id("dev.example.terminal");
    let incompatible = ExtensionLoader::new(trusted_keys(), HostContracts::new([]));
    assert!(incompatible.load_installed(&mut catalog, &id).is_err());
    assert!(incompatible.inspect_installed(&mut catalog, &id).is_ok());

    let directory = catalog.installed_directory(&id).unwrap();
    let other = extension_manifest(
        "dev.example.other",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    std::fs::write(
        directory.join(MANIFEST_NAME),
        serde_json::to_vec(&other).unwrap(),
    )
    .unwrap();
    assert!(loader().load_installed(&mut catalog, &id).is_err());
    assert!(incompatible.inspect_installed(&mut catalog, &id).is_err());
}

#[test]
fn reinstall_restores_manifest_for_legacy_packages() {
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
    let loader = loader();
    let id = id("dev.example.terminal");
    loader.install(&mut catalog, &package, true).unwrap();
    let directory = catalog.installed_directory(&id).unwrap();
    std::fs::remove_file(directory.join(MANIFEST_NAME)).unwrap();
    assert!(loader.load_installed(&mut catalog, &id).is_err());
    loader.install(&mut catalog, &package, true).unwrap();
    assert!(loader.load_installed(&mut catalog, &id).is_ok());
}

#[test]
fn reinstalling_the_same_package_does_not_rewrite_the_catalog() {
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
    let saved = std::fs::read(workspace.path().join("extensions").join("catalog.json")).unwrap();
    loader.install(&mut catalog, &package, true).unwrap();
    assert_eq!(
        std::fs::read(workspace.path().join("extensions").join("catalog.json")).unwrap(),
        saved
    );
}

#[test]
fn an_incompatible_package_is_declared_but_not_installed() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    // Host の版より新しい契約を要求する。
    let manifest = extension_manifest(
        "dev.example.future",
        &[(EXTENSION_CONTRACT, "99.0.0", "99.9.0")],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "future.snowfairy", &manifest, files);

    let outcome = loader()
        .install(&mut catalog, &package, true)
        .expect("署名は正しいので読み込み自体は成功する");
    assert!(!outcome.is_installed());
    assert!(matches!(
        outcome,
        InstallOutcome::Incompatible {
            ref reason,
            kept_previous: false,
            ..
        } if matches!(reason, host_extensions_entry::Incompatibility::VersionOutOfRange { .. })
    ));

    // 実体は置かず、非互換として宣言する。
    let state = catalog.get(&id("dev.example.future")).unwrap().state;
    assert!(!state.is_installed());
    assert!(!state.is_enabled());
    assert!(state.is_incompatible());
    assert!(
        !catalog
            .installed_directory(&id("dev.example.future"))
            .unwrap()
            .exists(),
        "非互換の package は展開しない"
    );

    // 非互換の拡張は有効にできない。
    assert!(
        loader()
            .set_enabled(&mut catalog, &id("dev.example.future"), true)
            .unwrap()
            .is_none()
    );
    assert!(
        !catalog
            .get(&id("dev.example.future"))
            .unwrap()
            .state
            .is_enabled()
    );
}

#[test]
fn a_package_that_requires_an_unprovided_contract_is_incompatible() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let manifest = extension_manifest(
        "dev.example.wasm",
        &[("snowfairy.extension.wasm", "1.0.0", "1.0.0")],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "wasm.snowfairy", &manifest, files);

    let outcome = loader().install(&mut catalog, &package, true).unwrap();
    assert!(matches!(
        outcome,
        InstallOutcome::Incompatible {
            reason: host_extensions_entry::Incompatibility::UnprovidedContract { .. },
            ..
        }
    ));
    assert!(
        catalog
            .get(&id("dev.example.wasm"))
            .unwrap()
            .state
            .is_incompatible()
    );
}

#[test]
fn an_incompatible_upgrade_keeps_the_installed_version() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let loader = loader();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let supported = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let package = write_package(workspace.path(), "supported.snowfairy", &supported, files);
    loader.install(&mut catalog, &package, true).unwrap();

    // 動いている版の上へ、非互換の版を入れようとする。
    let future = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, "99.0.0", "99.9.0")],
        files,
        |manifest| manifest["version"] = json!("9.0.0"),
    );
    let package = write_package(workspace.path(), "future.snowfairy", &future, files);
    let outcome = loader.install(&mut catalog, &package, true).unwrap();
    assert!(matches!(
        outcome,
        InstallOutcome::Incompatible {
            kept_previous: true,
            ..
        }
    ));

    // 動いている版の宣言と実体はそのまま残る。
    let entry = catalog.get(&id("dev.example.terminal")).unwrap();
    assert!(entry.state.is_installed());
    assert!(entry.state.is_enabled());
    assert!(!entry.state.is_incompatible());
    assert_eq!(entry.version, ExtensionVersion::parse("0.2.0").unwrap());
    assert_eq!(
        std::fs::read(
            catalog
                .installed_directory(&id("dev.example.terminal"))
                .unwrap()
                .join("extension.wasm")
        )
        .unwrap(),
        b"\0asm"
    );
}

#[test]
fn a_package_with_an_invalid_signature_is_not_installed_and_not_declared() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    // 署名の後に manifest を書き換え、宣言と署名を食い違わせる。
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let mut manifest = extension_manifest(
        "dev.example.tampered",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    manifest["version"] = json!("9.9.9");
    let package = write_package(workspace.path(), "tampered.snowfairy", &manifest, files);

    let error = loader()
        .install(&mut catalog, &package, true)
        .expect_err("署名が一致しない package は読み込まない");
    assert!(matches!(error, PackageError::Signature(_)), "{error:?}");
    assert_eq!(
        catalog.entries().count(),
        0,
        "署名が不正な package は id も信頼できないため目録に載せない"
    );
    assert!(
        !catalog
            .installed_directory(&id("dev.example.tampered"))
            .unwrap()
            .exists()
    );
}

#[test]
fn a_package_signed_with_an_untrusted_key_is_rejected() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let manifest = signed_manifest(
        "extension",
        "dev.example.untrusted",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        files,
        |manifest| manifest["key_id"] = json!("not-a-trusted-key"),
    );
    let package = write_package(workspace.path(), "untrusted.snowfairy", &manifest, files);

    let error = loader().install(&mut catalog, &package, true).unwrap_err();
    assert!(matches!(error, PackageError::Signature(_)), "{error:?}");
    assert_eq!(catalog.entries().count(), 0);
}

#[test]
fn a_tampered_file_is_rejected_by_the_sha256_check() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let declared: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let manifest = extension_manifest(
        "dev.example.tampered_file",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    // manifest は元の bytes を宣言したまま、zip には別の内容を入れる。
    let actual: &[(&str, &[u8])] = &[("extension.wasm", b"not wasm")];
    let package = write_package(
        workspace.path(),
        "tampered-file.snowfairy",
        &manifest,
        actual,
    );
    assert_ne!(declared[0].1, actual[0].1);

    let error = loader().install(&mut catalog, &package, true).unwrap_err();
    assert!(matches!(error, PackageError::Malformed(_)), "{error:?}");
    assert_eq!(catalog.entries().count(), 0);
}
