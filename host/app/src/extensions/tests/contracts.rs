use super::support::*;

#[test]
fn dispatch_contract_is_checked_against_the_startup_package() {
    use sha2::Digest as _;
    use std::io::Write as _;

    let state = tempfile::tempdir().unwrap();
    let mut contracts = HostContracts::current();
    for name in [
        host_extension_runtime::LIFECYCLE_CONTRACT,
        host_extension_runtime::DISPATCH_CONTRACT,
    ] {
        contracts.add_version(
            ContractId::try_new(name).unwrap(),
            semver::Version::new(1, 0, 0),
        );
    }
    let mut extensions = HostExtensions::load_with_development(Some(state.path()), true);
    extensions.loader = Loader::Ready(
        ExtensionLoader::new(TrustedKeys::repository().unwrap(), contracts)
            .allow_unsigned_local_development(),
    );
    for (id, dispatch) in [
        ("dev.example.dispatch", true),
        ("dev.example.legacy", false),
    ] {
        let component = b"fixture component";
        let mut requires = vec![serde_json::json!({
            "contract": host_extension_runtime::LIFECYCLE_CONTRACT, "minimum":"1.0.0", "maximum":"1.0.0"
        })];
        if dispatch {
            requires.push(serde_json::json!({
                "contract": host_extension_runtime::DISPATCH_CONTRACT, "minimum":"1.0.0", "maximum":"1.0.0"
            }));
        }
        let manifest = serde_json::json!({
            "schema":1, "kind":"extension", "id":id, "version":"1.0.0", "requires":requires,
            "files":[{"path":"extension.wasm", "sha256":format!("{:x}", sha2::Sha256::digest(component))}]
        });
        let path = state.path().join(format!("{id}.snowfairy"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zip.start_file("extension.wasm", options).unwrap();
        zip.write_all(component).unwrap();
        zip.finish().unwrap();
        extensions.install(&path, true).unwrap();
    }
    let (components, _, _, _, failures, _) = extensions.startup_components();
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(components.len(), 2);
    assert_eq!(
        extensions.declares_dispatch("dev.example.dispatch"),
        Ok(true)
    );
    assert_eq!(
        extensions.declares_dispatch("dev.example.legacy"),
        Ok(false)
    );
    assert!(extensions.declares_dispatch("dev.example.missing").is_err());
    extensions
        .set_enabled("dev.example.dispatch", false)
        .unwrap();
    assert_eq!(
        extensions.declares_dispatch("dev.example.dispatch"),
        Ok(true)
    );
    extensions.startup_components();
    assert!(
        extensions
            .declares_dispatch("dev.example.dispatch")
            .is_err()
    );
}

#[test]
fn git_capabilities_default_to_unapproved_and_follow_extension_approval() {
    use sha2::Digest as _;
    use std::io::Write as _;

    let state = tempfile::tempdir().unwrap();
    let mut contracts = HostContracts::current();
    for name in [
        host_extension_runtime::LIFECYCLE_CONTRACT,
        host_extension_runtime::DISPATCH_CONTRACT,
        protocol_types::extension_paths::CONTRACT,
    ] {
        contracts.add_version(
            ContractId::try_new(name).unwrap(),
            semver::Version::new(1, 0, 0),
        );
    }
    let mut extensions = HostExtensions::load_with_development(Some(state.path()), true);
    extensions.loader = Loader::Ready(
        ExtensionLoader::new(TrustedKeys::repository().unwrap(), contracts)
            .allow_unsigned_local_development(),
    );
    // git 拡張の package。schema 2 で能力を宣言する（署名なしの開発 package）。
    let component = b"fixture component";
    let manifest = serde_json::json!({
        "schema": 2, "kind": "extension", "id": "snowfairy.git", "version": "1.0.0",
        "requires": [
            {"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": host_extension_runtime::LIFECYCLE_CONTRACT, "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": host_extension_runtime::DISPATCH_CONTRACT, "minimum": "1.0.0", "maximum": "1.0.0"},
            {"contract": protocol_types::extension_paths::CONTRACT, "minimum": "1.0.0", "maximum": "1.0.0"},
        ],
        "capabilities": [
            {"id": protocol_wire::capability::WORKSPACE_GIT_READ, "version": "1.1.0"},
            {"id": protocol_wire::capability::WORKSPACE_GIT_WRITE, "version": "1.0.0"},
            {"id": "dev.unknown", "version": "1.0.0"},
        ],
        "dispatch": {
            "default": protocol_wire::capability::WORKSPACE_GIT_WRITE,
            "operations": {
                "git.v1.status": protocol_wire::capability::WORKSPACE_GIT_READ,
            },
            "payload_capabilities": [
                {
                    "operation": "git.v1.action",
                    "pointer": "/request/action/action",
                    "values": ["diff"],
                    "capability": protocol_wire::capability::WORKSPACE_GIT_READ,
                },
            ],
            "resource_fields": {"git.v1.discard_worktree": "worktree_id"},
        },
        "files": [{"path": "extension.wasm", "sha256": format!("{:x}", sha2::Sha256::digest(component))}],
    });
    let path = state.path().join("git.snowfairy");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("manifest.json", options).unwrap();
    zip.write_all(&serde_json::to_vec(&manifest).unwrap())
        .unwrap();
    zip.start_file("extension.wasm", options).unwrap();
    zip.write_all(component).unwrap();
    zip.finish().unwrap();
    extensions.install(&path, true).unwrap();
    let (_, _, _, runtime_ids, failures, _) = extensions.startup_components();
    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(runtime_ids, ["snowfairy.git"]);
    let path_extensions = extensions.path_extensions().unwrap();
    assert_eq!(path_extensions.resolver.as_deref(), Some("snowfairy.git"));
    assert_eq!(path_extensions.declared, ["snowfairy.git"]);

    // 未承認が既定。workspace.git.read / write は拡張 package の能力承認として扱う。
    assert!(
        !extensions
            .operation_capability_granted(
                "snowfairy.git",
                protocol_wire::capability::WORKSPACE_GIT_READ
            )
            .unwrap()
    );
    assert!(
        !extensions
            .operation_capability_granted(
                "snowfairy.git",
                protocol_wire::capability::WORKSPACE_GIT_WRITE
            )
            .unwrap()
    );
    let listed = extensions.capabilities("snowfairy.git").unwrap();
    assert_eq!(listed.capabilities.len(), 3);
    for capability in &listed.capabilities {
        if capability.id == "dev.unknown" {
            assert!(
                !capability.supported,
                "Host が強制しない能力を supported にしない: {capability:?}"
            );
            continue;
        }
        assert!(
            capability.supported,
            "git 拡張には git 能力を提供する: {capability:?}"
        );
        assert!(!capability.approved);
    }
    let digest = listed.manifest_digest.clone();

    // 承認は検証済み manifest の digest に結び付く。違う digest は拒否する。
    assert!(
        extensions
            .set_capability_approval(
                "snowfairy.git",
                protocol_wire::capability::WORKSPACE_GIT_READ,
                "1.1.0",
                true,
                "0".repeat(64).as_str(),
            )
            .is_err()
    );
    extensions
        .set_capability_approval(
            "snowfairy.git",
            protocol_wire::capability::WORKSPACE_GIT_READ,
            "1.1.0",
            true,
            &digest,
        )
        .unwrap();
    assert!(
        extensions
            .operation_capability_granted(
                "snowfairy.git",
                protocol_wire::capability::WORKSPACE_GIT_READ
            )
            .unwrap()
    );
    assert!(
        !extensions
            .operation_capability_granted(
                "snowfairy.git",
                protocol_wire::capability::WORKSPACE_GIT_WRITE
            )
            .unwrap(),
        "承認は能力ごとに独立する"
    );
    let listed = extensions.capabilities("snowfairy.git").unwrap();
    let read = listed
        .capabilities
        .iter()
        .find(|capability| capability.id == protocol_wire::capability::WORKSPACE_GIT_READ)
        .unwrap();
    assert!(read.approved);

    // 取消も能力単位で動く。
    extensions
        .set_capability_approval(
            "snowfairy.git",
            protocol_wire::capability::WORKSPACE_GIT_READ,
            "1.1.0",
            false,
            &digest,
        )
        .unwrap();
    assert!(
        !extensions
            .operation_capability_granted(
                "snowfairy.git",
                protocol_wire::capability::WORKSPACE_GIT_READ
            )
            .unwrap()
    );
    // 宣言していない能力は承認できない。
    assert!(
        extensions
            .set_capability_approval("snowfairy.git", "process.pty", "1.0.0", true, &digest,)
            .is_err()
    );
}
