use super::support::*;

#[test]
fn a_missing_journal_is_empty_and_creates_nothing() {
    let root = tempfile::tempdir().unwrap();
    assert!(load(root.path()).unwrap().is_empty());
    assert!(!journal_path(root.path()).exists());
}

#[test]
fn a_finished_operation_removes_the_journal() {
    let root = tempfile::tempdir().unwrap();
    begin_install(root.path(), "a", None);
    assert!(journal_path(root.path()).is_file());
    finish(root.path(), &id("a")).unwrap();
    assert!(!journal_path(root.path()).exists());
    assert!(
        finish(root.path(), &id("a")).is_ok(),
        "無い記録の完了は失敗しない"
    );
}

#[test]
fn phases_only_move_forward() {
    let root = tempfile::tempdir().unwrap();
    begin_install(root.path(), "a", None);
    advance(root.path(), &id("a"), PendingPhase::BackedUp).unwrap();
    // 古い段階への後退は無視する。
    advance(root.path(), &id("a"), PendingPhase::Prepared).unwrap();
    assert_eq!(
        load(root.path()).unwrap()[&id("a")].phase,
        PendingPhase::BackedUp
    );
    // 記録の無い操作の段階更新は失敗しない。
    assert!(advance(root.path(), &id("b"), PendingPhase::Swapped).is_ok());
}

#[test]
fn rolling_back_keeps_an_incompatible_declaration_intact() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    let incompatible = ExtensionEntry::new(
        id("a"),
        ExtensionVersion::parse("0.1.0").unwrap(),
        ExtensionState::incompatible(),
    );
    catalog.register(incompatible.clone()).unwrap();
    begin_install(catalog.root(), "a", Some(incompatible.clone()));
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();

    recover(&mut catalog).unwrap();
    assert_eq!(
        catalog.get(&id("a")).unwrap(),
        &incompatible,
        "非互換の印を unavailable で上書きしない"
    );
}

#[test]
fn a_crash_between_the_first_install_write_and_its_phase_record_is_rolled_back() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    // 初回導入で目録を書いた直後、段階を進める前に落ちた状態。
    // 実体はまだ無く、記録は `prepared` のままである。
    catalog.register(entry("a", true)).unwrap();
    begin_install(catalog.root(), "a", None);

    recover(&mut catalog).unwrap();
    assert!(catalog.get(&id("a")).is_none(), "実体の無い宣言を残さない");
    assert!(!journal_path(catalog.root()).exists());
}

#[test]
fn a_crash_between_the_write_and_its_phase_record_still_rolls_back() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();

    // 目録を書いた直後、段階を `catalog_written` へ進める前に落ちた状態。
    // 記録は `prepared` のままである。
    catalog
        .register(ExtensionEntry::new(
            id("a"),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));

    recover(&mut catalog).unwrap();
    let restored = catalog.get(&id("a")).unwrap();
    assert_eq!(restored.version, ExtensionVersion::parse("0.1.0").unwrap());
    assert!(restored.state.is_installed());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
}

#[test]
fn a_crash_between_the_backup_and_its_phase_record_still_rolls_back() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();

    // 退避した直後、段階を `backed_up` へ進める前に落ちた状態。
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();
    // 実際の導入は目録を先に新版へ書き、その後に退避する。ここでも新版の宣言を
    // 書いてから退避し、「目録は新版・実体は旧版」の中断を作る。
    catalog
        .register(ExtensionEntry::new(
            id("a"),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    let backup = swap_path(catalog.root(), &id("a"));
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::rename(&installed, &backup).unwrap();
    // 段階は `catalog_written` のまま。

    recover(&mut catalog).unwrap();
    let restored = catalog.get(&id("a")).unwrap();
    assert_eq!(
        restored.version,
        ExtensionVersion::parse("0.1.0").unwrap(),
        "新版の宣言を旧版へ戻す"
    );
    assert!(restored.state.is_installed());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
    assert!(!backup.exists());
}

#[test]
fn a_journal_at_prepared_does_not_touch_a_consistent_install() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();
    // 何も書き換えていない状態で落ちた（`begin` の直後）。
    begin_install(catalog.root(), "a", Some(entry("a", true)));

    recover(&mut catalog).unwrap();
    assert!(catalog.get(&id("a")).unwrap().state.is_installed());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
    assert!(!journal_path(catalog.root()).exists());
}

#[test]
fn an_interrupted_first_install_is_rolled_back_to_no_declaration() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    // 目録だけが先へ進み、実体が無い状態で落ちた。
    catalog.register(entry("a", true)).unwrap();
    begin_install(catalog.root(), "a", None);
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();

    assert_eq!(recover(&mut catalog).unwrap(), 1);
    assert!(catalog.get(&id("a")).is_none(), "実体の無い宣言は残さない");
    assert!(!journal_path(catalog.root()).exists());
}

#[test]
fn an_interruption_after_the_catalog_write_restores_the_old_declaration() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();

    // 新版を目録へ書いたが、旧版の退避はまだ。旧実体は installed/ に残っている。
    catalog
        .register(ExtensionEntry::new(
            id("a"),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();

    recover(&mut catalog).unwrap();
    let restored = catalog.get(&id("a")).unwrap();
    assert_eq!(restored.version, ExtensionVersion::parse("0.1.0").unwrap());
    assert!(restored.state.is_installed());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
}

#[test]
fn a_crash_after_placing_the_first_version_removes_the_orphan_files() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    // 初回導入で `place` まで進み、`swapped` を記録する前に落ちた状態。
    catalog.register(entry("a", true)).unwrap();
    begin_install(catalog.root(), "a", None);
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();
    advance(catalog.root(), &id("a"), PendingPhase::BackedUp).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"new").unwrap();

    recover(&mut catalog).unwrap();
    assert!(catalog.get(&id("a")).is_none(), "宣言を残さない");
    assert!(
        !catalog.installed_directory(&id("a")).unwrap().exists(),
        "置いたばかりの実体を孤児として残さない"
    );
}

#[test]
fn a_crash_after_placing_an_upgrade_restores_the_old_version() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();

    // 目録を新版へ書き、旧版を退避し、新版を置いたが `swapped` を記録する前に落ちた。
    catalog
        .register(ExtensionEntry::new(
            id("a"),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();
    let backup = swap_path(catalog.root(), &id("a"));
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::rename(&installed, &backup).unwrap();
    advance(catalog.root(), &id("a"), PendingPhase::BackedUp).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"new").unwrap();

    recover(&mut catalog).unwrap();
    let restored = catalog.get(&id("a")).unwrap();
    assert_eq!(restored.version, ExtensionVersion::parse("0.1.0").unwrap());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old",
        "置いたばかりの新版ではなく、退避した旧版を戻す"
    );
    assert!(!backup.exists());
}

#[test]
fn rollback_does_not_delete_files_that_existed_before_the_operation() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    // 目録に載っていないが実体だけある directory（手動配置など）。
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"kept").unwrap();
    catalog.register(entry("a", true)).unwrap();
    // 開始時に実体があったことを記録したうえで、`place` 前に落ちる。
    begin_install(catalog.root(), "a", Some(entry("a", true)));

    recover(&mut catalog).unwrap();
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"kept",
        "開始時からある実体を rollback が消さない"
    );
}

#[test]
fn an_interrupted_upgrade_restores_the_previous_version() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog.register(entry("a", true)).unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"old").unwrap();

    // 新版を目録へ書き、旧版を退避した後で落ちた。
    catalog
        .register(ExtensionEntry::new(
            id("a"),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::CatalogWritten).unwrap();
    let backup = swap_path(catalog.root(), &id("a"));
    fs::create_dir_all(backup.parent().unwrap()).unwrap();
    fs::rename(&installed, &backup).unwrap();
    advance(catalog.root(), &id("a"), PendingPhase::BackedUp).unwrap();

    recover(&mut catalog).unwrap();
    let restored = catalog.get(&id("a")).unwrap();
    assert_eq!(restored.version, ExtensionVersion::parse("0.1.0").unwrap());
    assert!(restored.state.is_installed());
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"old"
    );
    assert!(!backup.exists(), "退避先を残さない");
}

#[test]
fn a_finished_swap_keeps_the_new_version_and_cleans_the_backup() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = catalog(root.path());
    catalog
        .register(ExtensionEntry::new(
            id("a"),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    let installed = catalog.installed_directory(&id("a")).unwrap();
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("f"), b"new").unwrap();
    begin_install(catalog.root(), "a", Some(entry("a", true)));
    advance(catalog.root(), &id("a"), PendingPhase::Swapped).unwrap();
    let backup = swap_path(catalog.root(), &id("a"));
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("f"), b"old").unwrap();

    recover(&mut catalog).unwrap();
    assert_eq!(
        catalog.get(&id("a")).unwrap().version,
        ExtensionVersion::parse("0.2.0").unwrap()
    );
    assert_eq!(
        fs::read(catalog.installed_directory(&id("a")).unwrap().join("f")).unwrap(),
        b"new"
    );
    assert!(!backup.exists());
}
