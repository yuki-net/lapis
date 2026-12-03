use super::support::*;

#[test]
fn an_undeclared_file_is_rejected() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let manifest = extension_manifest(
        "dev.example.extra",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let with_extra: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm"), ("extra.sh", b"rm -rf")];
    let package = write_package(workspace.path(), "extra.snowfairy", &manifest, with_extra);
    assert_eq!(files.len(), 1);

    let error = loader().install(&mut catalog, &package, true).unwrap_err();
    assert!(matches!(error, PackageError::Malformed(_)), "{error:?}");
    assert_eq!(catalog.entries().count(), 0);
}

#[test]
fn a_host_package_kind_is_not_loaded_as_an_extension() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("host.json", b"{}")];
    // 種別は manifest が決める。同じ zip でも `kind` が host なら拡張として読まない。
    let manifest = signed_manifest(
        "host",
        "dev.example.host",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        files,
        |_| {},
    );
    let package = write_package(workspace.path(), "host.snowfairy-host", &manifest, files);

    let error = loader().install(&mut catalog, &package, true).unwrap_err();
    assert!(matches!(
        error,
        PackageError::NotAnExtension(PackageKind::Host)
    ));
    assert_eq!(catalog.entries().count(), 0);
}

#[test]
fn a_broken_or_missing_manifest_is_rejected() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let path = workspace.path().join("broken.snowfairy");
    std::fs::write(&path, b"not a zip").unwrap();
    assert!(matches!(
        loader().install(&mut catalog, &path, true),
        Err(PackageError::Malformed(_))
    ));

    // manifest の無い zip。
    use std::io::Write as _;
    let empty = workspace.path().join("empty.snowfairy");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&empty).unwrap());
    writer
        .start_file("extension.wasm", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"\0asm").unwrap();
    writer.finish().unwrap();
    assert!(matches!(
        loader().install(&mut catalog, &empty, true),
        Err(PackageError::Malformed(_))
    ));
    assert_eq!(catalog.entries().count(), 0);
}

#[test]
fn reinstalling_a_compatible_version_clears_the_incompatible_declaration() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let loader = loader();
    let future = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, "99.0.0", "99.9.0")],
    );
    let package = write_package(workspace.path(), "future.snowfairy", &future, files);
    loader.install(&mut catalog, &package, true).unwrap();
    assert!(
        catalog
            .get(&id("dev.example.terminal"))
            .unwrap()
            .state
            .is_incompatible()
    );

    // Host が対応する版の package を入れ直すと、宣言は導入済みへ戻る。
    let supported = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let package = write_package(workspace.path(), "supported.snowfairy", &supported, files);
    let outcome = loader.install(&mut catalog, &package, true).unwrap();
    assert!(outcome.is_installed());
    let state = catalog.get(&id("dev.example.terminal")).unwrap().state;
    assert!(state.is_installed());
    assert!(state.is_enabled());
    assert!(!state.is_incompatible());
}

#[test]
fn installing_with_a_stale_catalog_keeps_other_declarations() {
    let workspace = tempfile::tempdir().unwrap();
    let mut stale = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    stale
        .register(ExtensionEntry::new(
            id("dev.example.other"),
            ExtensionVersion::parse("0.1.0").unwrap(),
            ExtensionState::installed(false),
        ))
        .unwrap();

    // 別の入口が同じ目録へ宣言を足す。
    let mut other = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    other
        .register(ExtensionEntry::new(
            id("dev.example.later"),
            ExtensionVersion::parse("0.1.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    drop(other);

    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "terminal.snowfairy", &manifest, files);
    loader().install(&mut stale, &package, true).unwrap();

    let entries: Vec<_> = ExtensionCatalog::open(workspace.path().join("extensions"))
        .unwrap()
        .entries()
        .map(|entry| entry.id.as_str().to_owned())
        .collect();
    assert_eq!(
        entries,
        vec![
            "dev.example.later",
            "dev.example.other",
            "dev.example.terminal"
        ],
        "古い写しの読み込みで、別の入口が足した宣言を失わない"
    );
}

#[test]
fn disabling_and_enabling_is_a_declaration_change_reflected_on_restart() {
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
    let registration = loader
        .set_enabled(&mut catalog, &id("dev.example.terminal"), false)
        .unwrap()
        .expect("導入済みなので変更できる");
    assert_eq!(registration, host_extensions_entry::Registration::Updated);

    // 同じ状態への再登録は file を書き換えない。
    let saved = std::fs::read(workspace.path().join("extensions").join("catalog.json")).unwrap();
    assert_eq!(
        loader
            .set_enabled(&mut catalog, &id("dev.example.terminal"), false)
            .unwrap(),
        Some(host_extensions_entry::Registration::Unchanged)
    );
    assert_eq!(
        std::fs::read(workspace.path().join("extensions").join("catalog.json")).unwrap(),
        saved
    );

    // 再起動（目録の開き直し）で無効が反映される。
    let reopened = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let entry = reopened.get(&id("dev.example.terminal")).unwrap();
    assert!(entry.state.is_installed());
    assert!(!entry.state.is_enabled());
    assert!(
        reopened
            .installed_directory(&id("dev.example.terminal"))
            .unwrap()
            .exists(),
        "無効化は package を取り除かない"
    );

    // 有効に戻せる。
    let mut reopened = reopened;
    assert_eq!(
        loader
            .set_enabled(&mut reopened, &id("dev.example.terminal"), true)
            .unwrap(),
        Some(host_extensions_entry::Registration::Updated)
    );
}

#[test]
fn a_version_upgrade_replaces_the_installed_package() {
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

    let new: &[(&str, &[u8])] = &[("extension.wasm", b"new")];
    let upgraded = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        new,
        |manifest| manifest["version"] = json!("0.3.0"),
    );
    let package = write_package(workspace.path(), "new.snowfairy", &upgraded, new);
    loader.install(&mut catalog, &package, true).unwrap();

    let entry = catalog.get(&id("dev.example.terminal")).unwrap();
    assert_eq!(entry.version, ExtensionVersion::parse("0.3.0").unwrap());
    assert_eq!(
        std::fs::read(
            catalog
                .installed_directory(&id("dev.example.terminal"))
                .unwrap()
                .join("extension.wasm")
        )
        .unwrap(),
        b"new",
        "旧版の file を残さない"
    );
    assert_eq!(catalog.entries().count(), 1);
}

#[test]
fn a_package_with_a_trailing_dot_path_is_rejected() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("a.txt.", b"x")];
    let manifest = signed_manifest(
        "extension",
        "dev.example.dot",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        files,
        |_| {},
    );
    let package = write_package(workspace.path(), "dot.snowfairy", &manifest, files);

    let error = loader().install(&mut catalog, &package, true).unwrap_err();
    assert!(matches!(error, PackageError::Malformed(_)), "{error:?}");
    assert_eq!(catalog.entries().count(), 0);
}
