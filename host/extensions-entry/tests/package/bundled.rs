use super::support::*;

#[test]
fn bundled_first_install_never_overwrites_disabled_or_removed_catalog_entries() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path().join("extensions");
    let mut first = ExtensionCatalog::open(root.clone()).unwrap();
    let mut stale = ExtensionCatalog::open(root).unwrap();
    let manifest = extension_manifest(
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let package = write_package(
        workspace.path(),
        "bundled.snowfairy",
        &manifest,
        &[("extension.wasm", b"\0asm")],
    );
    let loader = loader();
    assert!(
        loader
            .install_if_missing(&mut first, &package, true)
            .unwrap()
            .is_some()
    );
    let id = id("dev.example.terminal");
    loader.set_enabled(&mut first, &id, false).unwrap();
    assert!(
        loader
            .install_if_missing(&mut stale, &package, true)
            .unwrap()
            .is_none()
    );
    assert!(!stale.get(&id).unwrap().state.is_enabled());
    loader.remove(&mut first, &id).unwrap();
    assert!(
        loader
            .install_if_missing(&mut stale, &package, true)
            .unwrap()
            .is_none()
    );
    assert!(!stale.get(&id).unwrap().state.is_installed());
}

#[test]
fn bundled_upgrade_preserves_user_state_and_requires_same_signer_and_newer_version() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"old")];
    let requirements = &[(EXTENSION_CONTRACT, host_version(), host_version())];
    let refs: Vec<_> = requirements
        .iter()
        .map(|(id, min, max)| (*id, min.as_str(), max.as_str()))
        .collect();
    let old = signed_manifest("extension", "dev.example.update", &refs, files, |m| {
        m["version"] = json!("0.1.0")
    });
    let old_path = write_package(root.path(), "old.snowfairy", &old, files);
    let loader = loader();
    loader
        .install_or_upgrade_bundled(&mut catalog, &old_path, true)
        .unwrap();
    let id = id("dev.example.update");
    loader.set_enabled(&mut catalog, &id, false).unwrap();
    let new_files: &[(&str, &[u8])] = &[("extension.wasm", b"new")];
    let new = signed_manifest("extension", "dev.example.update", &refs, new_files, |m| {
        m["version"] = json!("0.2.0")
    });
    let new_path = write_package(root.path(), "new.snowfairy", &new, new_files);
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &new_path, true)
            .unwrap()
            .unwrap()
            .is_installed()
    );
    let entry = catalog.get(&id).unwrap();
    assert_eq!(entry.version.as_str(), "0.2.0");
    assert!(!entry.state.is_enabled());
    assert_eq!(
        loader.load_installed(&mut catalog, &id).unwrap().files["extension.wasm"],
        b"new"
    );
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &old_path, true)
            .unwrap()
            .is_none()
    );
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &new_path, true)
            .unwrap()
            .is_none()
    );
    loader.remove(&mut catalog, &id).unwrap();
    let latest = signed_manifest("extension", "dev.example.update", &refs, new_files, |m| {
        m["version"] = json!("0.3.0")
    });
    let latest_path = write_package(root.path(), "latest.snowfairy", &latest, new_files);
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &latest_path, true)
            .unwrap()
            .is_none()
    );
    assert!(!catalog.get(&id).unwrap().state.is_installed());
}

#[test]
fn development_refresh_replaces_same_version_only_for_the_same_signer() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let version = host_version();
    let requires = &[(EXTENSION_CONTRACT, version.as_str(), version.as_str())];
    let old_files: &[(&str, &[u8])] = &[("extension.wasm", b"old")];
    let new_files: &[(&str, &[u8])] = &[("extension.wasm", b"new")];
    let old = signed_manifest(
        "extension",
        "dev.example.refresh",
        requires,
        old_files,
        |_| {},
    );
    let new = signed_manifest(
        "extension",
        "dev.example.refresh",
        requires,
        new_files,
        |_| {},
    );
    let old = write_package(root.path(), "old.snowfairy", &old, old_files);
    let new = write_package(root.path(), "new.snowfairy", &new, new_files);
    let loader = loader();
    let id = id("dev.example.refresh");
    loader
        .install_or_upgrade_bundled(&mut catalog, &old, true)
        .unwrap();
    loader.set_enabled(&mut catalog, &id, false).unwrap();
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &new, true)
            .unwrap()
            .is_none()
    );
    assert!(
        loader
            .refresh_development_bundled(&mut catalog, &new, true)
            .unwrap()
            .is_some()
    );
    assert!(!catalog.get(&id).unwrap().state.is_enabled());
    assert_eq!(
        loader.load_installed(&mut catalog, &id).unwrap().files["extension.wasm"],
        b"new"
    );
    assert!(
        loader
            .refresh_development_bundled(&mut catalog, &new, true)
            .unwrap()
            .is_none()
    );
    loader.remove(&mut catalog, &id).unwrap();
    assert!(
        loader
            .refresh_development_bundled(&mut catalog, &old, true)
            .unwrap()
            .is_none()
    );
    assert!(!catalog.get(&id).unwrap().state.is_installed());
}

#[test]
fn bundled_upgrade_does_not_replace_another_signer_or_incompatible_package() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let registry = format!(
        r#"{{"schema":1,"keys":{{"{KEY_ID}":"{}","other":"{}"}}}}"#,
        public_key(),
        public_key()
    );
    let loader = ExtensionLoader::new(
        TrustedKeys::parse(registry.as_bytes()).unwrap(),
        HostContracts::current(),
    );
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"old")];
    let version = host_version();
    let requires = &[(EXTENSION_CONTRACT, version.as_str(), version.as_str())];
    let old = signed_manifest("extension", "dev.example.update", requires, files, |m| {
        m["version"] = json!("0.1.0")
    });
    let path = write_package(root.path(), "old.snowfairy", &old, files);
    loader
        .install_or_upgrade_bundled(&mut catalog, &path, true)
        .unwrap();
    let other = signed_manifest("extension", "dev.example.update", requires, files, |m| {
        m["version"] = json!("0.2.0");
        m["key_id"] = json!("other");
    });
    let path = write_package(root.path(), "other.snowfairy", &other, files);
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &path, true)
            .unwrap()
            .is_none()
    );
    assert!(
        loader
            .refresh_development_bundled(&mut catalog, &path, true)
            .unwrap()
            .is_none()
    );
    let incompatible = signed_manifest(
        "extension",
        "dev.example.update",
        &[(EXTENSION_CONTRACT, "999.0.0", "999.0.0")],
        files,
        |m| m["version"] = json!("0.2.0"),
    );
    let path = write_package(root.path(), "incompatible.snowfairy", &incompatible, files);
    assert!(matches!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &path, true)
            .unwrap(),
        Some(InstallOutcome::Incompatible {
            kept_previous: true,
            ..
        })
    ));
    assert_eq!(
        catalog
            .get(&id("dev.example.update"))
            .unwrap()
            .version
            .as_str(),
        "0.1.0"
    );
}

#[test]
fn a_bundled_manifest_marks_bundled_policy_installs_only() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let version = host_version();
    let requires = &[(EXTENSION_CONTRACT, version.as_str(), version.as_str())];
    let manifest = signed_manifest("extension", "dev.example.bundled", requires, files, |m| {
        m["bundled"] = json!(true);
    });
    let package = write_package(root.path(), "bundled.snowfairy", &manifest, files);
    let loader = loader();
    let id = id("dev.example.bundled");

    // 同梱経路の導入では目録の宣言が bundled になり、manifest からも読める。
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &package, true)
            .unwrap()
            .is_some()
    );
    assert!(catalog.get(&id).unwrap().bundled);
    assert!(
        loader
            .load_installed(&mut catalog, &id)
            .unwrap()
            .manifest
            .bundled
    );
    // 目録を読み直しても印は保たれる。
    let reopened = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    assert!(reopened.get(&id).unwrap().bundled);

    // 同じ package の明示的な導入では bundled にならない。
    let mut other = ExtensionCatalog::open(root.path().join("other")).unwrap();
    assert!(
        loader
            .install(&mut other, &package, true)
            .unwrap()
            .is_installed()
    );
    assert!(!other.get(&id).unwrap().bundled);

    // 有効化の変更では印は変わらない。
    let mut catalog = reopened;
    loader.set_enabled(&mut catalog, &id, false).unwrap();
    assert!(catalog.get(&id).unwrap().bundled);
    // 同梱拡張の取り外しは拒否され、印も導入状態も実体も変わらない (#463)。
    let error = loader
        .remove(&mut catalog, &id)
        .expect_err("同梱拡張は取り除けない");
    assert!(matches!(&error, PackageError::Bundled(entry) if *entry == id));
    assert_eq!(error.code(), Some(host_extensions_entry::BUNDLED_EXTENSION));
    let entry = catalog.get(&id).unwrap();
    assert!(entry.bundled && entry.state.is_installed());
    assert!(
        catalog
            .installed_directory(&id)
            .unwrap()
            .join("extension.wasm")
            .is_file()
    );
    assert!(
        !root.path().join("extensions").join("journal.json").exists(),
        "拒否では journal を残さない"
    );
}

#[test]
fn removing_a_bundled_extension_is_refused_while_a_normal_extension_still_removes() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let version = host_version();
    let requires = &[(EXTENSION_CONTRACT, version.as_str(), version.as_str())];
    let bundled_manifest =
        signed_manifest("extension", "dev.example.bundled", requires, files, |m| {
            m["bundled"] = json!(true);
        });
    let bundled_package = write_package(root.path(), "bundled.snowfairy", &bundled_manifest, files);
    let plain_manifest = signed_manifest("extension", "dev.example.plain", requires, files, |_| {});
    let plain_package = write_package(root.path(), "plain.snowfairy", &plain_manifest, files);
    let loader = loader();
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &bundled_package, true)
            .unwrap()
            .is_some()
    );
    assert!(
        loader
            .install(&mut catalog, &plain_package, true)
            .unwrap()
            .is_installed()
    );
    let bundled_id = id("dev.example.bundled");
    let plain_id = id("dev.example.plain");
    assert!(catalog.get(&bundled_id).unwrap().bundled);
    assert!(!catalog.get(&plain_id).unwrap().bundled);

    // 同梱拡張の取り外しは BUNDLED_EXTENSION で拒否され、目録も実体も変わらない。
    let error = loader
        .remove(&mut catalog, &bundled_id)
        .expect_err("同梱拡張は取り除けない");
    assert!(matches!(&error, PackageError::Bundled(entry) if *entry == bundled_id));
    assert_eq!(error.code(), Some(host_extensions_entry::BUNDLED_EXTENSION));
    assert!(
        error
            .to_string()
            .contains(host_extensions_entry::BUNDLED_EXTENSION)
    );
    let entry = catalog.get(&bundled_id).unwrap();
    assert!(entry.bundled && entry.state.is_installed());
    assert!(
        catalog
            .installed_directory(&bundled_id)
            .unwrap()
            .join("extension.wasm")
            .is_file(),
        "拒否で実体を失わない"
    );
    assert!(!root.path().join("extensions").join("journal.json").exists());

    // 同梱でない拡張の取り外しはこれまでどおり動く。
    loader.remove(&mut catalog, &plain_id).unwrap();
    let entry = catalog.get(&plain_id).unwrap();
    assert!(!entry.state.is_installed());
    assert!(!entry.bundled);
    assert!(!catalog.installed_directory(&plain_id).unwrap().exists());
}

#[test]
fn a_manifest_without_bundled_defaults_to_false_and_a_non_bool_bundled_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let version = host_version();
    let requires = &[(EXTENSION_CONTRACT, version.as_str(), version.as_str())];
    let loader = loader();

    // bundled を宣言しない manifest は false として読む。
    let manifest = signed_manifest("extension", "dev.example.plain", requires, files, |_| {});
    let package = write_package(root.path(), "plain.snowfairy", &manifest, files);
    assert!(
        loader
            .install_or_upgrade_bundled(&mut catalog, &package, true)
            .unwrap()
            .is_some()
    );
    let plain = id("dev.example.plain");
    assert!(!catalog.get(&plain).unwrap().bundled);
    assert!(
        !loader
            .load_installed(&mut catalog, &plain)
            .unwrap()
            .manifest
            .bundled
    );

    // bool でない bundled は署名が正しくても拒否する。
    let bad = signed_manifest("extension", "dev.example.bad", requires, files, |m| {
        m["bundled"] = json!("yes");
    });
    let bad_path = write_package(root.path(), "bad.snowfairy", &bad, files);
    assert!(loader.install(&mut catalog, &bad_path, true).is_err());
    assert!(catalog.get(&id("dev.example.bad")).is_none());
}
