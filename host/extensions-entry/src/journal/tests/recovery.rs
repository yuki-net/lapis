use super::support::*;

#[test]
fn an_interrupted_remove_restores_the_files_and_declaration() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();

    // 実体を退避したが、目録はまだ「未導入」へ変えていない。
    let backup = swap_path(catalog.root(), &id("a"));
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::rename(&installed, &backup).unwrap();
    begin(
        catalog.root(),
        &id("a"),
        PendingOperation::Remove,
        Some(entry("a", true)),
    )
    .unwrap();
    advance(catalog.root(), &id("a"), PendingPhase::BackedUp).unwrap();

    recover(&mut catalog).unwrap();
    assert!(catalog.get(&id("a")).unwrap().state.is_installed());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
}

#[test]
fn recovery_is_idempotent_when_interrupted_again() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::BackedUp).unwrap();

    // 1 回目の回復で落ちた状況を、同じ段階のまま 2 回回復して確かめる。
    recover(&mut catalog).unwrap();
    store(
        catalog.root(),
        &BTreeMap::from([(
            id("a"),
            PendingInstall {
                id: id("a"),
                operation: PendingOperation::Install,
                phase: PendingPhase::BackedUp,
                previous: Some(entry("a", true)),
                target_existed: true,
            },
        )]),
    )
    .unwrap();
    recover(&mut catalog).unwrap();
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
    assert!(catalog.get(&id("a")).unwrap().state.is_installed());
}

#[test]
fn concurrent_recovery_leaves_a_consistent_state() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::BackedUp).unwrap();

    // 2 つの入口が同時に起動しても、lock で直列化され同じ結果になる。
    let directory = catalog.root().to_path_buf();
    drop(catalog);
    let first = std::thread::spawn({
        let directory = directory.clone();
        move || {
            let mut catalog = ExtensionCatalog::open(directory).unwrap();
            recover(&mut catalog).map(|_| ())
        }
    });
    let second = std::thread::spawn({
        let directory = directory.clone();
        move || {
            let mut catalog = ExtensionCatalog::open(directory).unwrap();
            recover(&mut catalog).map(|_| ())
        }
    });
    first.join().unwrap().unwrap();
    second.join().unwrap().unwrap();

    let reopened = ExtensionCatalog::open(directory).unwrap();
    let restored = reopened.get(&id("a")).unwrap();
    assert!(restored.state.is_installed());
    assert_eq!(restored.version, ExtensionVersion::parse("0.1.0").unwrap());
}

#[test]
fn an_unreadable_journal_is_reported_instead_of_ignored() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    fs::create_dir_all(catalog.root()).unwrap();
    fs::write(
        catalog.root().join(JOURNAL_FILE),
        br#"{"schema":99,"pending":[]}"#,
    )
    .unwrap();
    assert!(matches!(
        recover(&mut catalog),
        Err(ExtensionCatalogError::UnsupportedSchema(99))
    ));

    fs::write(catalog.root().join(JOURNAL_FILE), b"not json").unwrap();
    assert!(matches!(
        recover(&mut catalog),
        Err(ExtensionCatalogError::Invalid(_))
    ));
}

#[test]
fn a_declaration_without_a_journal_entry_is_left_alone() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    // 宣言だけを登録する段階を、回復が書き換えない。
    catalog.register(entry("a", true)).unwrap();
    assert_eq!(recover(&mut catalog).unwrap(), 0);
    assert!(catalog.get(&id("a")).unwrap().state.is_installed());
}

#[test]
fn stray_staging_directories_are_removed() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    let installed = catalog.root().join("installed");
    let staging = installed.join(".staging-leftover");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("f"), b"x").unwrap();

    recover(&mut catalog).unwrap();
    assert!(!staging.exists());
}
