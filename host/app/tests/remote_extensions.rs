//! 拡張操作の capability ゲートと拡張カタログを QUIC 無しで検証する。
//!
//! かつて `tests/quic.rs` に実接続で置いていた `extensions_list_reports_the_host_catalog_to_a_reader` /
//! `extension_contributions_reach_a_remote_reader_after_restart` のロジック部分。
//! 拡張カタログ・署名の検証は Host の責務のため Host 側に残す。

mod common;

use client_api::*;
use common::{Scope, env, forbidden, grant, handle, owner_capabilities, runtime};
use host::BackendHost;

fn extension_capabilities(extra: &[&str]) -> CapabilitySet {
    let mut capabilities = vec![CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap()];
    capabilities.extend(
        extra
            .iter()
            .map(|value| CapabilityId::try_new(*value).unwrap()),
    );
    CapabilitySet::try_new(capabilities).unwrap()
}

fn dispatch_request() -> HostExtensionDispatchRequest {
    HostExtensionDispatchRequest {
        id: "dev.example.missing".into(),
        operation: "inspect".into(),
        payload: "{}".into(),
    }
}

fn capability_request() -> HostExtensionSetCapabilityRequest {
    HostExtensionSetCapabilityRequest {
        id: "dev.example.one".into(),
        manifest_digest: "a".repeat(64),
        capability: "process.pty".into(),
        version: "1.0.0".into(),
        approved: false,
    }
}

/// 拡張の各操作は対応する capability を要求する。目録の読み取りは extensions.read。
#[test]
fn extension_requests_require_the_matching_capability() {
    let env = env();
    let rt = runtime();

    // 目録が空の間は既定の応答が返る。
    let (_reader_credential, reader) = grant(
        &env,
        Scope::Workspace,
        "extension-reader",
        &extension_capabilities(&[capability::EXTENSIONS_READ]),
    );
    assert_eq!(
        handle(
            &rt,
            &env,
            &reader,
            1,
            RequestBody::HostExtensions(HostExtensionsListRequest {})
        ),
        ResponseBody::HostExtensions(HostExtensionsListResponse::default())
    );
    assert!(forbidden(handle(
        &rt,
        &env,
        &reader,
        2,
        RequestBody::HostExtensionSetEnabled(HostExtensionSetEnabledRequest {
            id: "dev.example.terminal".into(),
            enabled: false
        })
    )));
    assert!(forbidden(handle(
        &rt,
        &env,
        &reader,
        3,
        RequestBody::HostExtensionSetCapability(capability_request())
    )));
    assert!(forbidden(handle(
        &rt,
        &env,
        &reader,
        4,
        RequestBody::HostExtensionDispatch(dispatch_request())
    )));

    // 宣言を要求しない接続は目録すら読めない。
    let (_unread_credential, unread) = grant(
        &env,
        Scope::Workspace,
        "extension-unread",
        &extension_capabilities(&[]),
    );
    assert!(forbidden(handle(
        &rt,
        &env,
        &unread,
        5,
        RequestBody::HostExtensions(HostExtensionsListRequest {})
    )));

    // 目録へ登録すると、所有者は有効化を反映できる。
    let mut catalog =
        extensions_entry::ExtensionCatalog::open(env.state.path().join("extensions")).unwrap();
    catalog
        .register(extensions_entry::ExtensionEntry::new(
            extensions_entry::ExtensionPackageId::try_new("dev.example.one").unwrap(),
            extensions_entry::ExtensionVersion::parse("0.2.0").unwrap(),
            extensions_entry::ExtensionState::installed(true),
        ))
        .unwrap();
    drop(catalog);
    let (_owner_credential, owner) =
        grant(&env, Scope::Owner, "extension-owner", &owner_capabilities());
    assert_eq!(
        handle(
            &rt,
            &env,
            &owner,
            6,
            RequestBody::HostExtensionSetEnabled(HostExtensionSetEnabledRequest {
                id: "dev.example.one".to_owned(),
                enabled: false
            })
        ),
        ResponseBody::HostExtensionSetEnabled(HostExtensionSetEnabledResponse {
            id: "dev.example.one".to_owned(),
            enabled: false
        })
    );
    let reopened =
        extensions_entry::ExtensionCatalog::open(env.state.path().join("extensions")).unwrap();
    assert!(
        !reopened
            .get(&extensions_entry::ExtensionPackageId::try_new("dev.example.one").unwrap())
            .unwrap()
            .state
            .is_enabled()
    );

    // extensions.manage は有効化と能力設定ができるが、dispatch はできない。
    let (_manager_credential, manager) = grant(
        &env,
        Scope::Workspace,
        "extension-manager",
        &extension_capabilities(&[capability::EXTENSIONS_MANAGE]),
    );
    assert!(
        manager
            .capabilities()
            .iter()
            .any(|c| c.as_str() == capability::EXTENSIONS_MANAGE)
    );
    assert!(
        !manager
            .capabilities()
            .iter()
            .any(|c| c.as_str() == capability::HOST_MANAGE)
    );
    assert_eq!(
        handle(
            &rt,
            &env,
            &manager,
            7,
            RequestBody::HostExtensionSetEnabled(HostExtensionSetEnabledRequest {
                id: "dev.example.one".to_owned(),
                enabled: true
            })
        ),
        ResponseBody::HostExtensionSetEnabled(HostExtensionSetEnabledResponse {
            id: "dev.example.one".to_owned(),
            enabled: true
        })
    );
    assert_eq!(
        handle(
            &rt,
            &env,
            &manager,
            8,
            RequestBody::HostExtensionSetCapability(capability_request())
        ),
        ResponseBody::HostExtensionSetCapability(HostExtensionSetCapabilityResponse {
            id: "dev.example.one".into(),
            manifest_digest: "a".repeat(64),
            capability: "process.pty".into(),
            version: "1.0.0".into(),
            approved: false
        })
    );
    assert!(forbidden(handle(
        &rt,
        &env,
        &manager,
        9,
        RequestBody::HostExtensionDispatch(dispatch_request())
    )));

    // dispatch は extensions.execute か host.manage が要る。未宣言の拡張なら FORBIDDEN 以外の
    // error になる。reserved operation は拒否され、session は切れない。
    let result = handle(
        &rt,
        &env,
        &owner,
        10,
        RequestBody::HostExtensionDispatch(dispatch_request()),
    );
    assert!(
        matches!(result, ResponseBody::Error(ref error) if error.code.as_str() != FORBIDDEN),
        "undeclared extension dispatch fails without FORBIDDEN: {result:?}"
    );
    let reserved = handle(
        &rt,
        &env,
        &owner,
        11,
        RequestBody::HostExtensionDispatch(HostExtensionDispatchRequest {
            id: "dev.example.one".into(),
            operation: "lapis.system.release-claims".into(),
            payload: "{}".into(),
        }),
    );
    assert!(
        matches!(reserved, ResponseBody::Error(ref error)
            if error.code.as_str() != FORBIDDEN
                && error.detail.as_deref().is_some_and(|detail| detail.contains("reserved extension operation"))),
        "reserved extension operation must be rejected: {reserved:?}"
    );
    assert!(matches!(
        handle(
            &rt,
            &env,
            &owner,
            12,
            RequestBody::WorkspaceList(WorkspaceListRequest::default())
        ),
        ResponseBody::WorkspaceList(_)
    ));
}

/// 署名済みの `.lapis` package を組み立てる。開発 mode の Host が署名なしも受け付ける。
fn write_package(
    directory: &std::path::Path,
    files: &[(&str, &[u8])],
    manifest: &serde_json::Value,
) -> std::path::PathBuf {
    use std::io::Write as _;
    let path = directory.join("package.lapis");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("manifest.json", options).unwrap();
    writer
        .write_all(&serde_json::to_vec(manifest).unwrap())
        .unwrap();
    for (name, bytes) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    path
}

/// 開発 mode の署名なし package でも、導入した translations は再起動後にそのまま読める。
/// （かつて tests/quic.rs が実接続の HostExtensions 経由で検証していた内容）
#[test]
fn unsigned_development_package_translations_survive_a_restart() {
    use sha2::Digest as _;
    let state = tempfile::tempdir().unwrap();
    let contents = r#"{"schema":1,"translations":[{"target":"dev.example.terminal","locale":"ja-JP","messages":{"title":"端末"}},{"target":"lapis.core","locale":"fr-FR","messages":{"command.save-document":"Enregistrer"}}]}"#
        .as_bytes();
    let manifest = serde_json::json!({
        "schema": 1, "kind": "extension", "id": "dev.example.japanese", "version": "0.1.0",
        "requires": [{"contract":"lapis.extension.contributions", "minimum":"1.0.0", "maximum":"1.0.0"}],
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
        "lapis.core"
    );
    assert_eq!(
        contributions[0].declaration.translations[1].messages["command.save-document"],
        "Enregistrer"
    );
}
