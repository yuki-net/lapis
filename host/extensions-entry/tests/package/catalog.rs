use super::support::*;

#[test]
fn removing_a_package_keeps_the_extension_data() {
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
    std::fs::write(
        catalog
            .data_directory(&id("dev.example.terminal"))
            .unwrap()
            .join("settings.json"),
        b"{}",
    )
    .unwrap();

    loader
        .remove(&mut catalog, &id("dev.example.terminal"))
        .unwrap();
    let entry = catalog.get(&id("dev.example.terminal")).unwrap();
    assert!(!entry.state.is_installed());
    assert!(!entry.state.is_enabled());
    assert!(
        !catalog
            .installed_directory(&id("dev.example.terminal"))
            .unwrap()
            .exists()
    );
    assert!(
        catalog
            .data_directory(&id("dev.example.terminal"))
            .unwrap()
            .join("settings.json")
            .is_file(),
        "拡張データは再導入で引き継ぐため残す"
    );

    // 目録に無い ID は取り除けない。
    assert!(
        loader
            .remove(&mut catalog, &id("dev.example.none"))
            .is_err()
    );
}

#[test]
fn a_catalog_written_before_the_incompatible_state_is_readable() {
    let workspace = tempfile::tempdir().unwrap();
    let directory = workspace.path().join("extensions");
    std::fs::create_dir_all(&directory).unwrap();
    // `incompatible` を導入する前の目録。省略時は false として読む。
    std::fs::write(
        directory.join("catalog.json"),
        r#"{"schema":1,"extensions":[{"id":"dev.example.old","version":"0.1.0","installed":true,"enabled":false}]}"#,
    )
    .unwrap();
    let catalog = ExtensionCatalog::open(directory).unwrap();
    let state = catalog.get(&id("dev.example.old")).unwrap().state;
    assert!(state.is_installed());
    assert!(!state.is_enabled());
    assert!(!state.is_incompatible());
}

#[test]
fn contract_ids_and_ranges_are_validated() {
    assert!(ContractId::try_new(EXTENSION_CONTRACT).is_ok());
    assert!(ContractId::try_new("Snowfairy.Extension").is_err());
    // 範囲の逆転は manifest の読み込みで拒否する。
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let manifest = extension_manifest(
        "dev.example.reversed",
        &[("snowfairy.extension", "2.0.0", "1.0.0")],
    );
    let package = write_package(workspace.path(), "reversed.snowfairy", &manifest, files);
    assert!(matches!(
        loader().install(&mut catalog, &package, true),
        Err(PackageError::Malformed(_))
    ));
}

#[test]
fn declarations_are_aggregated_from_the_catalog() {
    let workspace = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(workspace.path().join("extensions")).unwrap();
    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let package = write_package(workspace.path(), "terminal.snowfairy", &manifest, files);
    loader().install(&mut catalog, &package, true).unwrap();
    catalog
        .register(ExtensionEntry::new(
            id("dev.example.pending"),
            ExtensionVersion::parse("0.1.0").unwrap(),
            ExtensionState::incompatible(),
        ))
        .unwrap();

    let declarations = host_extensions_entry::ExtensionDeclarations::from_catalog(&catalog);
    assert_eq!(
        declarations
            .extensions
            .iter()
            .map(|declaration| (
                declaration.id.as_str(),
                declaration.installed,
                declaration.enabled,
                declaration.incompatible
            ))
            .collect::<Vec<_>>(),
        vec![
            ("dev.example.pending", false, false, true),
            ("dev.example.terminal", true, true, false),
        ]
    );
    assert_eq!(
        declarations
            .loaded()
            .map(|declaration| declaration.id.as_str())
            .collect::<Vec<_>>(),
        vec!["dev.example.terminal"]
    );
}
