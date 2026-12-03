//! 拡張操作の capability ゲートと拡張カタログを QUIC 無しで検証する。
//!
//! 拡張カタログ・署名の検証は Host の責務のため Host 側に残す。

mod common;

use common::{Scope, env, forbidden, grant, handle, owner_capabilities, runtime};
use host_app::BackendHost;
use protocol_wire::*;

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
        host_extensions_entry::ExtensionCatalog::open(env.state.path().join("extensions")).unwrap();
    catalog
        .register(host_extensions_entry::ExtensionEntry::new(
            host_extensions_entry::ExtensionPackageId::try_new("dev.example.one").unwrap(),
            host_extensions_entry::ExtensionVersion::parse("0.2.0").unwrap(),
            host_extensions_entry::ExtensionState::installed(true),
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
        host_extensions_entry::ExtensionCatalog::open(env.state.path().join("extensions")).unwrap();
    assert!(
        !reopened
            .get(&host_extensions_entry::ExtensionPackageId::try_new("dev.example.one").unwrap())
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
            operation: "snowfairy.system.release-claims".into(),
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

/// dispatch は package の承認だけでなく、呼び出し元 Session の git 能力も要求する。
#[test]
fn git_dispatch_requires_the_session_capability() {
    let env = env();
    let rt = runtime();
    let dispatch = |operation: &str| {
        RequestBody::HostExtensionDispatch(HostExtensionDispatchRequest {
            id: "snowfairy.git".into(),
            operation: operation.into(),
            payload: "{}".into(),
        })
    };
    let dispatch_action = |action: &str| {
        RequestBody::HostExtensionDispatch(HostExtensionDispatchRequest {
            id: "snowfairy.git".into(),
            operation: "git.v1.action".into(),
            payload: serde_json::json!({
                "request": { "action": { "action": action, "path": "note.txt" } },
            })
            .to_string(),
        })
    };

    // extensions.execute だけでは git の読み取りはできない。
    let (_executor_credential, executor) = grant(
        &env,
        Scope::Workspace,
        "git-executor",
        &extension_capabilities(&[capability::EXTENSIONS_EXECUTE]),
    );
    let denied = handle(&rt, &env, &executor, 1, dispatch("git.v1.status"));
    assert!(
        matches!(denied, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| detail.contains("workspace.git.read"))),
        "read 能力の無い Session は status を dispatch できない: {denied:?}"
    );
    let denied = handle(&rt, &env, &executor, 2, dispatch("git.v1.create_worktree"));
    assert!(
        matches!(denied, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| detail.contains("workspace.git.write"))),
        "write 能力の無い Session は worktree を作れない: {denied:?}"
    );

    // 能力を持つ Session は Session の関門を通過し、拡張の有無の判定へ進む。
    let (_reader_credential, reader) = grant(
        &env,
        Scope::Workspace,
        "git-reader",
        &extension_capabilities(&[capability::EXTENSIONS_EXECUTE, "workspace.git.read"]),
    );
    let passed = handle(&rt, &env, &reader, 3, dispatch("git.v1.status"));
    assert!(
        matches!(passed, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| !detail.contains("workspace.git.read"))),
        "能力を持つ Session は Session の関門を通過する: {passed:?}"
    );

    // read-only の action は read 承認だけで通る。
    let diff = handle(&rt, &env, &reader, 4, dispatch_action("diff"));
    assert!(
        matches!(diff, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| !detail.contains("workspace.git.read"))),
        "read-only action は read 承認で通過する: {diff:?}"
    );
    // 変更する action は write 承認を要求する。
    let stage = handle(&rt, &env, &reader, 5, dispatch_action("stage"));
    assert!(
        matches!(stage, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| detail.contains("workspace.git.write"))),
        "write 能力の無い Session は変更 action を dispatch できない: {stage:?}"
    );
}

/// `host.extensions.event`（拡張イベントの発行）は host.manage を要求する。
///
/// extension_id を呼び出し元が自由に選べるため、extensions.execute だけでは他の拡張に
/// なりすませてしまう。認可を通過した要求は runtime の検証へ進み、未登録の拡張なら
/// NOT_FOUND になる (#491)。
#[test]
fn extension_event_publish_requires_host_manage() {
    let env = env();
    let rt = runtime();

    let event_request = || {
        RequestBody::HostExtensionEvent(HostExtensionEventRequest {
            workspace_id: env.workspace.clone(),
            extension_id: "dev.example.one".into(),
            topic: "status.changed".into(),
            payload: ExtensionEventPayload::try_new(serde_json::json!({"branch": "main"})).unwrap(),
        })
    };

    // extensions.read / extensions.manage だけでは発行できない。
    let (_reader_credential, reader) = grant(
        &env,
        Scope::Workspace,
        "event-reader",
        &extension_capabilities(&[capability::EXTENSIONS_READ]),
    );
    assert!(forbidden(handle(&rt, &env, &reader, 1, event_request())));
    let (_manager_credential, manager) = grant(
        &env,
        Scope::Workspace,
        "event-manager",
        &extension_capabilities(&[capability::EXTENSIONS_MANAGE]),
    );
    assert!(forbidden(handle(&rt, &env, &manager, 2, event_request())));

    // extensions.execute でも発行できない。発行元を拡張に束縛できないため、
    // Web のような Session に発行を許すと他の拡張の名前を借りられてしまう。
    let (_executor_credential, executor) = grant(
        &env,
        Scope::Workspace,
        "event-executor",
        &extension_capabilities(&[capability::EXTENSIONS_EXECUTE]),
    );
    assert!(forbidden(handle(&rt, &env, &executor, 3, event_request())));

    // host.manage を持つ Session だけが capability 検証を通過し、runtime の検証結果が返る。
    let (_owner_credential, owner) =
        grant(&env, Scope::Owner, "event-owner", &owner_capabilities());
    assert!(matches!(
        handle(
            &rt,
            &env,
            &owner,
            4,
            RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                workspace_id: env.workspace.clone(),
            })
        ),
        ResponseBody::WorkspaceConnect(_)
    ));
    let result = handle(&rt, &env, &owner, 5, event_request());
    assert!(
        matches!(result, ResponseBody::Error(ref error) if error.code.as_str() == NOT_FOUND),
        "この環境には発行可能な拡張が無いため未登録扱いで拒否される: {result:?}"
    );
}

/// Web の capability（extensions.execute を含む）だけを持つ Session は、`snowfairy.git` を
/// 名乗って拡張イベントを発行できない。
///
/// workspace.git.read を持つ Session には Git 拡張のイベントが伏せ字なしで届くため、
/// 発行を許すと偽の `git.status_changed` で本物の status を捨てさせられる (#491)。
#[test]
fn web_session_cannot_publish_as_the_git_extension() {
    let env = env();
    let rt = runtime();
    // client/core/src/web_capabilities.rs の Web Session と同じ集合。
    let (_web_credential, web) = grant(
        &env,
        Scope::Workspace,
        "web-session",
        &extension_capabilities(&[
            capability::WORKSPACES,
            capability::WORKSPACES_CONNECT,
            capability::WORKSPACES_SWITCH,
            capability::WORKSPACE_SYNC,
            capability::WORKSPACE_TERMINAL,
            capability::WORKSPACE_GIT_READ,
            capability::WORKBENCH_WRITE,
            capability::DOCUMENTS_READ,
            capability::DOCUMENTS_WRITE,
            capability::FILES_READ,
            capability::FILES_WRITE,
            capability::EXTENSIONS_READ,
            capability::EXTENSIONS_MANAGE,
            capability::EXTENSIONS_EXECUTE,
        ]),
    );
    let publish = |number: u64, payload: serde_json::Value| {
        handle(
            &rt,
            &env,
            &web,
            number,
            RequestBody::HostExtensionEvent(HostExtensionEventRequest {
                workspace_id: env.workspace.clone(),
                extension_id: "snowfairy.git".into(),
                topic: "git.status_changed".into(),
                payload: ExtensionEventPayload::try_new(payload).unwrap(),
            }),
        )
    };
    // revision を巨大値にすれば、Desktop 側の購読が以後の本物の status を捨てる。
    assert!(forbidden(publish(
        1,
        serde_json::json!({"revision": u64::MAX, "status": {"branch": "forged"}})
    )));
}

/// 署名済みの `.snowfairy` package を組み立てる。開発 mode の Host が署名なしも受け付ける。
fn write_package(
    directory: &std::path::Path,
    files: &[(&str, &[u8])],
    manifest: &serde_json::Value,
) -> std::path::PathBuf {
    use std::io::Write as _;
    let path = directory.join("package.snowfairy");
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
