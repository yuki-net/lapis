use super::support::*;

#[test]
fn capability_approval_is_scoped_to_signed_package_and_persists() {
    use host_extensions_entry::{
        CAPABILITY_PACKAGE_SCHEMA, CapabilityApprovals, PackageCapability,
    };
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let manifest = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        files,
        |value| {
            value["schema"] = json!(CAPABILITY_PACKAGE_SCHEMA);
            value["capabilities"] = json!([{"id":"process.pty", "version":"1.0.0"}]);
        },
    );
    let path = write_package(root.path(), "terminal.snowfairy", &manifest, files);
    let loader = loader();
    loader.install(&mut catalog, &path, true).unwrap();
    let package = loader
        .load_installed(&mut catalog, &id("dev.example.terminal"))
        .unwrap();
    let capability = package.manifest.capabilities[0].clone();
    let approvals = CapabilityApprovals::new(catalog.root().to_path_buf());
    assert!(!approvals.is_granted(&package, &capability).unwrap());
    approvals.set(&package, &capability, true).unwrap();
    let reopened = CapabilityApprovals::new(catalog.root().to_path_buf());
    assert!(reopened.is_granted(&package, &capability).unwrap());
    let other = PackageCapability {
        id: capability.id.clone(),
        version: semver::Version::new(2, 0, 0),
    };
    assert!(!reopened.is_granted(&package, &other).unwrap());
    assert!(reopened.set(&package, &other, true).is_err());

    // 同じ ID・version でも署名対象が変われば承認は引き継がれない。
    let updated = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        files,
        |value| {
            value["schema"] = json!(CAPABILITY_PACKAGE_SCHEMA);
            value["capabilities"] =
                json!([{"id":"process.pty", "version":"1.0.0"}, {"id":"other", "version":"1.0.0"}]);
        },
    );
    let updated_path = write_package(root.path(), "updated.snowfairy", &updated, files);
    assert!(
        loader
            .refresh_development_bundled(&mut catalog, &updated_path, true)
            .unwrap()
            .is_some()
    );
    let updated_package = loader
        .load_installed(&mut catalog, &id("dev.example.terminal"))
        .unwrap();
    assert!(!reopened.is_granted(&updated_package, &capability).unwrap());
    reopened.set(&package, &capability, false).unwrap();
    assert!(!reopened.is_granted(&package, &capability).unwrap());
    reopened.set(&updated_package, &capability, true).unwrap();
    let other_capability = updated_package
        .manifest
        .capabilities
        .iter()
        .find(|item| item.id.as_str() == "other")
        .unwrap();
    reopened
        .set(&updated_package, other_capability, true)
        .unwrap();
    reopened
        .revoke_capability(&id("dev.example.terminal"), &capability.id)
        .unwrap();
    assert!(!reopened.is_granted(&updated_package, &capability).unwrap());
    assert!(
        reopened
            .is_granted(&updated_package, other_capability)
            .unwrap()
    );
    reopened.set(&updated_package, &capability, true).unwrap();
    loader
        .remove(&mut catalog, &id("dev.example.terminal"))
        .unwrap();
    loader.install(&mut catalog, &updated_path, true).unwrap();
    let reinstalled = loader
        .load_installed(&mut catalog, &id("dev.example.terminal"))
        .unwrap();
    assert!(!reopened.is_granted(&reinstalled, &capability).unwrap());
    std::fs::write(catalog.root().join("capability-approvals.json"), b"broken").unwrap();
    assert!(reopened.is_granted(&package, &capability).is_err());
    assert!(
        loader
            .remove(&mut catalog, &id("dev.example.terminal"))
            .is_err()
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
fn capability_declaration_is_signed_and_legacy_packages_stay_valid() {
    use host_extensions_entry::CAPABILITY_PACKAGE_SCHEMA;
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let mut manifest = signed_manifest(
        "extension",
        "dev.example.terminal",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
        files,
        |value| {
            value["schema"] = json!(CAPABILITY_PACKAGE_SCHEMA);
            value["capabilities"] = json!([{"id":"process.pty", "version":"1.0.0"}]);
        },
    );
    manifest["capabilities"][0]["version"] = json!("2.0.0");
    let path = write_package(root.path(), "tampered.snowfairy", &manifest, files);
    assert!(loader().install(&mut catalog, &path, true).is_err());
    let legacy = extension_manifest(
        "dev.example.legacy",
        &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
    );
    let path = write_package(root.path(), "legacy.snowfairy", &legacy, files);
    loader().install(&mut catalog, &path, true).unwrap();
    assert!(
        loader()
            .load_installed(&mut catalog, &id("dev.example.legacy"))
            .unwrap()
            .manifest
            .capabilities
            .is_empty()
    );
}

#[test]
fn invalid_capability_declarations_are_rejected_even_when_signed() {
    use host_extensions_entry::CAPABILITY_PACKAGE_SCHEMA;
    let root = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(root.path().join("extensions")).unwrap();
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    let malformed = [
        json!([{"id":"process.pty", "version":"0.1.0"}]),
        json!([{"id":"process.pty", "version":"1.0.0", "extra":true}]),
        json!([{"id":"process.pty", "version":"1.0.0"}, {"id":"process.pty", "version":"1.0.0"}]),
    ];
    for (index, capabilities) in malformed.into_iter().enumerate() {
        let manifest = signed_manifest(
            "extension",
            "dev.example.terminal",
            &[(EXTENSION_CONTRACT, &host_version(), &host_version())],
            files,
            |value| {
                value["schema"] = json!(CAPABILITY_PACKAGE_SCHEMA);
                value["capabilities"] = capabilities;
            },
        );
        let path = write_package(
            root.path(),
            &format!("invalid-{index}.snowfairy"),
            &manifest,
            files,
        );
        assert!(loader().install(&mut catalog, &path, true).is_err());
    }
}
