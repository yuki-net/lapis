use super::support::*;

#[test]
fn a_host_without_a_state_directory_declares_no_extensions() {
    let extensions = HostExtensions::load(None);
    assert!(extensions.list().unwrap().extensions.is_empty());
    assert!(
        extensions
            .install(std::path::Path::new("missing.snowfairy"), true)
            .is_err(),
        "state directory が無ければ package を読み込まない"
    );
}

#[test]
fn the_declaration_reports_installed_and_enabled_separately() {
    let directory = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(directory.path().join("extensions")).unwrap();
    catalog.register(entry("dev.example.one", true)).unwrap();
    catalog.register(entry("dev.example.two", false)).unwrap();
    drop(catalog);

    let list = HostExtensions::load(Some(directory.path())).list().unwrap();
    assert_eq!(
        list.extensions,
        vec![
            HostExtension {
                id: "dev.example.one".to_owned(),
                version: "0.1.0".to_owned(),
                installed: true,
                enabled: true,
                active: None,
                incompatible: false,
                bundled: false,
            },
            HostExtension {
                id: "dev.example.two".to_owned(),
                version: "0.1.0".to_owned(),
                installed: true,
                enabled: false,
                active: None,
                incompatible: false,
                bundled: false,
            },
        ]
    );
}

#[test]
fn the_declaration_exposes_the_bundled_flag_of_bundled_installs() {
    let directory = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(directory.path().join("extensions")).unwrap();
    catalog
        .register(ExtensionEntry::bundled(
            ExtensionPackageId::try_new("dev.example.terminal").unwrap(),
            ExtensionVersion::parse("0.1.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    catalog.register(entry("dev.example.plain", true)).unwrap();
    drop(catalog);

    let list = HostExtensions::load(Some(directory.path())).list().unwrap();
    let bundled = list
        .extensions
        .iter()
        .find(|extension| extension.id == "dev.example.terminal")
        .unwrap();
    assert!(bundled.bundled);
    let plain = list
        .extensions
        .iter()
        .find(|extension| extension.id == "dev.example.plain")
        .unwrap();
    assert!(!plain.bundled);
}

#[test]
fn the_declaration_marks_incompatible_packages_apart_from_missing_ones() {
    let directory = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(directory.path().join("extensions")).unwrap();
    catalog
        .register(ExtensionEntry::new(
            ExtensionPackageId::try_new("dev.example.future").unwrap(),
            ExtensionVersion::parse("1.0.0").unwrap(),
            ExtensionState::incompatible(),
        ))
        .unwrap();
    drop(catalog);

    let list = HostExtensions::load(Some(directory.path())).list().unwrap();
    let declaration = &list.extensions[0];
    assert!(declaration.incompatible);
    assert!(!declaration.installed);
    assert!(!declaration.enabled);
}

#[test]
fn an_unreadable_catalog_reports_an_error_and_is_not_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("extensions");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("catalog.json"), b"broken").unwrap();

    let extensions = HostExtensions::load(Some(directory.path()));
    assert!(extensions.list().is_err());
    assert_eq!(std::fs::read(root.join("catalog.json")).unwrap(), b"broken");
}

#[test]
fn enabling_a_missing_extension_changes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let extensions = HostExtensions::load(Some(directory.path()));
    assert!(extensions.list().unwrap().extensions.is_empty());
    assert!(
        extensions
            .set_enabled("dev.example.none", true)
            .unwrap()
            .is_none()
    );
    assert!(extensions.list().unwrap().extensions.is_empty());
}
