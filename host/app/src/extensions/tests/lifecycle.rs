use super::support::*;

#[test]
fn runtime_contributions_require_a_successfully_active_instance() {
    let contribution = StartupContribution {
        payload: protocol_wire::HostExtensionContributions {
            extension_id: "dev.example.extension".into(),
            views: None,
            chrome: None,
            declaration: protocol_types::extension_ui::StaticContributions {
                schema: 1,
                default_locale: "en-US".into(),
                settings: Vec::new(),
                themes: Vec::new(),
                translations: Vec::new(),
            },
        },
        requires_runtime: true,
    };
    assert!(!contribution.available(&[]));
    assert!(!contribution.available(&["other".into()]));
    assert!(contribution.available(&["dev.example.extension".into()]));
    let data_only = StartupContribution {
        requires_runtime: false,
        ..contribution
    };
    assert!(data_only.available(&[]));
}

#[test]
fn explicitly_configured_publisher_keys_fail_closed_when_invalid() {
    let directory = tempfile::tempdir().unwrap();
    let registry_dir = directory.path().join("extensions");
    std::fs::create_dir_all(&registry_dir).unwrap();
    assert!(trusted_keys(Some(directory.path())).is_ok());
    std::fs::write(
        registry_dir.join("trusted-keys.json"),
        br#"{"schema":1,"keys":{}}"#,
    )
    .unwrap();
    assert!(trusted_keys(Some(directory.path())).is_ok());
    std::fs::write(registry_dir.join("trusted-keys.json"), b"not json").unwrap();
    assert!(trusted_keys(Some(directory.path())).is_err());
    let host = HostExtensions::load(Some(directory.path()));
    assert!(host.loader().is_err());
    assert!(host.list().is_ok());
}

#[test]
fn an_unrecovered_error_stops_the_declaration_list() {
    let directory = tempfile::tempdir().unwrap();
    let extensions = HostExtensions::load(Some(directory.path()));
    assert!(extensions.list().is_ok());

    // 回復に失敗した操作を記録すると、以後の宣言公開を止める。
    extensions.record_recovery_failure(&host_extensions_entry::PackageError::Unrecovered {
        cause: "配置に失敗".to_owned(),
        recovery: "旧版を戻せない".to_owned(),
    });
    assert!(
        extensions.list().is_err(),
        "実体と宣言が食い違ったまま宣言を配らない"
    );
}

#[test]
fn an_ordinary_install_error_keeps_publishing_the_declaration() {
    let directory = tempfile::tempdir().unwrap();
    let extensions = HostExtensions::load(Some(directory.path()));
    // 目録を変更していない失敗では、宣言の公開を止めない。
    extensions.record_recovery_failure(&host_extensions_entry::PackageError::Malformed(
        "manifest がない".to_owned(),
    ));
    assert!(extensions.list().unwrap().extensions.is_empty());
}

#[test]
fn invalid_bundled_package_does_not_hide_a_later_valid_package() {
    use sha2::Digest as _;
    use std::io::Write as _;

    let state = tempfile::tempdir().unwrap();
    let bundled = tempfile::tempdir().unwrap();
    std::fs::write(bundled.path().join("00-bad.snowfairy"), b"invalid").unwrap();
    let data = b"{}";
    let manifest = serde_json::json!({
        "schema": 1, "kind": "extension", "id": "dev.example.good", "version": "1.0.0",
        "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}],
        "files": [{"path": "data.json", "sha256": format!("{:x}", sha2::Sha256::digest(data))}]
    });
    let file = std::fs::File::create(bundled.path().join("01-good.snowfairy")).unwrap();
    let mut archive = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    archive.start_file("manifest.json", options).unwrap();
    archive
        .write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    archive.start_file("data.json", options).unwrap();
    archive.write_all(data).unwrap();
    archive.finish().unwrap();

    let host = HostExtensions::load_with_development(Some(state.path()), true);
    assert!(host.install_bundled(bundled.path()).is_err());
    let list = host.list().unwrap();
    assert_eq!(list.extensions.len(), 1);
    assert_eq!(list.extensions[0].id, "dev.example.good");
}
