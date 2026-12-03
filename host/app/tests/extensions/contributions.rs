use host_app::BackendHost;
use host_extensions_entry::{
    ExtensionCatalog, ExtensionEntry, ExtensionPackageId, ExtensionState, ExtensionVersion,
};

use super::support::{entry, write_package};

#[test]
fn view_declarations_require_their_own_contract_and_are_published() {
    use sha2::Digest as _;
    let state = tempfile::tempdir().unwrap();
    let host =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    for (id, declared) in [
        ("dev.example.badview", false),
        ("dev.example.goodview", true),
    ] {
        let data = serde_json::to_vec(&serde_json::json!({
            "schema":1,
            "translations":[{"target":id,"locale":"en-US","messages":{"title":"Example"}}]
        }))
        .unwrap();
        let views = serde_json::to_vec(&serde_json::json!({
            "schema":1,"views":[{"id":format!("{id}.view"),"content_type":"snowfairy.content.example.v1",
            "title":"title","default_zone":"bottom"}]
        })).unwrap();
        let mut requires = vec![
            serde_json::json!({"contract":"snowfairy.extension","minimum":"1.0.0","maximum":"1.0.0"}),
            serde_json::json!({"contract":"snowfairy.extension.contributions","minimum":"1.0.0","maximum":"1.0.0"}),
        ];
        if declared {
            requires.push(serde_json::json!({"contract":"snowfairy.extension.views","minimum":"1.0.0","maximum":"1.0.0"}));
        }
        let manifest = serde_json::json!({
            "schema":1,"kind":"extension","id":id,"version":"1.0.0","requires":requires,
            "files":[
                {"path":"contributions.json","sha256":format!("{:x}",sha2::Sha256::digest(&data))},
                {"path":"views.json","sha256":format!("{:x}",sha2::Sha256::digest(&views))}
            ]
        });
        let package = write_package(
            state.path(),
            &[("contributions.json", &data), ("views.json", &views)],
            &manifest,
        );
        host.install_extension(&package, true).unwrap();
    }
    drop(host);
    let restarted =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    assert!(
        restarted
            .extension_startup_errors()
            .contains_key("dev.example.badview")
    );
    let published = restarted.extensions().unwrap().contributions;
    let good = published
        .iter()
        .find(|item| item.extension_id == "dev.example.goodview")
        .unwrap();
    assert_eq!(
        good.views.as_ref().unwrap().views[0].id,
        "dev.example.goodview.view"
    );
    assert!(
        !published
            .iter()
            .any(|item| item.extension_id == "dev.example.badview")
    );
}

#[test]
fn chrome_declarations_require_their_own_contract_and_are_published() {
    use sha2::Digest as _;
    let state = tempfile::tempdir().unwrap();
    let host =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    for (id, command) in [
        ("dev.example.badchrome", "dev.example.other.save"),
        ("dev.example.goodchrome", "dev.example.goodchrome.save"),
    ] {
        let data = serde_json::to_vec(&serde_json::json!({
            "schema":1,
            "translations":[{"target":id,"locale":"en-US","messages":{"save":"Save"}}]
        }))
        .unwrap();
        let chrome = serde_json::to_vec(&serde_json::json!({
            "schema":1,
            "commands":[{"id":command,"label":"save","icon":"save"}],
            "menu_items":[{"id":format!("{id}.menu-save"),"menu":"file","label":"save","command":command,"order":0}]
        }))
        .unwrap();
        let manifest = serde_json::json!({
            "schema":1,"kind":"extension","id":id,"version":"1.0.0",
            "requires":[
                {"contract":"snowfairy.extension.contributions","minimum":"1.0.0","maximum":"1.0.0"},
                {"contract":"snowfairy.extension.chrome","minimum":"1.0.0","maximum":"1.0.0"}
            ],
            "files":[
                {"path":"contributions.json","sha256":format!("{:x}",sha2::Sha256::digest(&data))},
                {"path":"chrome.json","sha256":format!("{:x}",sha2::Sha256::digest(&chrome))}
            ]
        });
        let package = write_package(
            state.path(),
            &[("contributions.json", &data), ("chrome.json", &chrome)],
            &manifest,
        );
        host.install_extension(&package, true).unwrap();
    }
    drop(host);
    let restarted =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    assert!(
        restarted
            .extension_startup_errors()
            .contains_key("dev.example.badchrome")
    );
    let published = restarted.extensions().unwrap().contributions;
    let good = published
        .iter()
        .find(|item| item.extension_id == "dev.example.goodchrome")
        .unwrap();
    assert_eq!(
        good.chrome.as_ref().unwrap().commands[0].id.as_str(),
        "dev.example.goodchrome.save"
    );
    assert!(
        !published
            .iter()
            .any(|item| item.extension_id == "dev.example.badchrome")
    );
}

#[test]
fn contributions_without_versioned_contract_or_over_the_limit_are_not_published() {
    use sha2::Digest as _;
    let state = tempfile::tempdir().unwrap();
    let host =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    let make_package = |id: &str, contents: &[u8], requires: serde_json::Value| {
        let manifest = serde_json::json!({
            "schema": 1, "kind": "extension", "id": id, "version": "0.1.0", "requires": requires,
            "files": [{"path": "contributions.json", "sha256": format!("{:x}", sha2::Sha256::digest(contents))}]
        });
        write_package(state.path(), &[("contributions.json", contents)], &manifest)
    };
    let package = make_package(
        "dev.example.no-contract",
        br#"{"schema":1}"#,
        serde_json::json!([
            {"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"}
        ]),
    );
    host.install_extension(&package, true).unwrap();
    let oversized = vec![b' '; 256 * 1024 + 1];
    let package = make_package(
        "dev.example.oversized",
        &oversized,
        serde_json::json!([
            {"contract": "snowfairy.extension.contributions", "minimum": "1.0.0", "maximum": "1.0.0"}
        ]),
    );
    host.install_extension(&package, true).unwrap();
    drop(host);
    let restarted =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    assert!(restarted.extensions().unwrap().contributions.is_empty());
    assert!(
        restarted
            .extension_startup_errors()
            .contains_key("dev.example.no-contract")
    );
    assert!(
        restarted
            .extension_startup_errors()
            .contains_key("dev.example.oversized")
    );
}

/// 開発 mode の署名なし package でも、導入した translations は再起動後にそのまま読める。
#[test]
fn unsigned_development_package_translations_survive_a_restart() {
    use sha2::Digest as _;
    let state = tempfile::tempdir().unwrap();
    let contents = r#"{"schema":1,"translations":[{"target":"dev.example.terminal","locale":"ja-JP","messages":{"title":"端末"}},{"target":"snowfairy.core","locale":"fr-FR","messages":{"command.save-document":"Enregistrer"}}]}"#
        .as_bytes();
    let manifest = serde_json::json!({
        "schema": 1, "kind": "extension", "id": "dev.example.japanese", "version": "0.1.0",
        "requires": [{"contract":"snowfairy.extension.contributions", "minimum":"1.0.0", "maximum":"1.0.0"}],
        "files": [{"path":"contributions.json", "sha256":format!("{:x}", sha2::Sha256::digest(contents))}]
    });
    let package = write_package(state.path(), &[("contributions.json", contents)], &manifest);
    let installer =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    assert!(
        installer
            .install_extension(&package, true)
            .unwrap()
            .is_installed()
    );
    drop(installer);

    let restarted =
        BackendHost::start_development_with_state_directory(state.path().to_owned()).unwrap();
    let contributions = restarted.extensions().unwrap().contributions;
    assert_eq!(contributions.len(), 1);
    assert_eq!(contributions[0].extension_id, "dev.example.japanese");
    assert_eq!(
        contributions[0].declaration.translations[0].target,
        "dev.example.terminal"
    );
    assert_eq!(
        contributions[0].declaration.translations[0].messages["title"],
        "端末"
    );
    assert_eq!(
        contributions[0].declaration.translations[1].target,
        "snowfairy.core"
    );
    assert_eq!(
        contributions[0].declaration.translations[1].messages["command.save-document"],
        "Enregistrer"
    );
}

/// バンドル拡張は `host.extensions.list` に `bundled: true` で載るが、取り外しは
/// `BUNDLED_EXTENSION` で拒否される (#463)。同梱でない拡張はこれまでどおり取り除ける。
#[test]
fn a_bundled_extension_is_listed_but_cannot_be_removed() {
    let state = tempfile::tempdir().unwrap();
    let mut catalog = ExtensionCatalog::open(state.path().join("extensions")).unwrap();
    catalog
        .register(ExtensionEntry::bundled(
            ExtensionPackageId::try_new("snowfairy.terminal").unwrap(),
            ExtensionVersion::parse("0.2.0").unwrap(),
            ExtensionState::installed(true),
        ))
        .unwrap();
    catalog.register(entry("dev.example.plain", true)).unwrap();
    drop(catalog);

    let host = BackendHost::start_with_state_directory(state.path().to_owned()).unwrap();
    let listed = host.extensions().unwrap().extensions;
    let bundled = listed
        .iter()
        .find(|extension| extension.id == "snowfairy.terminal")
        .unwrap();
    assert!(bundled.installed && bundled.enabled && bundled.bundled);

    // 取り外しは code 付きで拒否され、宣言は導入済みのまま変わらない。
    let error = host
        .remove_extension("snowfairy.terminal")
        .expect_err("同梱拡張は取り除けない");
    assert!(error.contains("BUNDLED_EXTENSION"), "{error}");
    let after = host.extensions().unwrap().extensions;
    let bundled = after
        .iter()
        .find(|extension| extension.id == "snowfairy.terminal")
        .unwrap();
    assert!(bundled.installed && bundled.bundled);

    // 同梱でない拡張の取り外しはこれまでどおり動く。
    host.remove_extension("dev.example.plain").unwrap();
    let after = host.extensions().unwrap().extensions;
    let plain = after
        .iter()
        .find(|extension| extension.id == "dev.example.plain")
        .unwrap();
    assert!(!plain.installed && !plain.bundled);

    // 有効化・無効化は同梱拡張にも許す（トグルであり取り外しではない）。
    assert!(
        host.set_extension_enabled("snowfairy.terminal", false)
            .unwrap()
            .is_some()
    );
    assert!(
        !host
            .extensions()
            .unwrap()
            .extensions
            .iter()
            .find(|extension| extension.id == "snowfairy.terminal")
            .unwrap()
            .enabled
    );
}
