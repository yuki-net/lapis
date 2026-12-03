use super::support::*;

#[cfg(windows)]
#[test]
fn pty_requires_approval_and_revocation_reclaims_sessions() {
    use host_extension_runtime::supervisor::HostCallHandler;
    use std::sync::Arc;

    let _test_lock = PTY_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let state = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("extension.wasm"), b"component").unwrap();
    std::fs::write(
        source.path().join("extension.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": "dev.example.pty", "version": "1.0.0",
            "requires": [{"contract": "snowfairy.extension", "minimum": "1.0.0", "maximum": "1.0.0"},
                         {"contract": "snowfairy.process.pty", "minimum": "1.0.0", "maximum": "1.0.0"}],
            "capabilities": [{"id": "process.pty", "version": "1.0.0"}],
            "files": ["extension.wasm"]
        }))
        .unwrap(),
    )
    .unwrap();
    let archive = state.path().join("fixture.snowfairy");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = std::process::Command::new("python");
    command
        .current_dir(root)
        .args(["-m", "tools.extensions.package"])
        .arg(source.path())
        .arg(&archive)
        .arg("--development");
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000);
    assert!(command.status().unwrap().success());
    let mut extensions = HostExtensions::load_with_development(Some(state.path()), true);
    let mut contracts = HostContracts::current();
    contracts.add_version(
        ContractId::try_new("snowfairy.process.pty").unwrap(),
        semver::Version::new(1, 0, 0),
    );
    extensions.loader = Loader::Ready(
        ExtensionLoader::new(TrustedKeys::repository().unwrap(), contracts)
            .allow_unsigned_local_development(),
    );
    let extensions = Arc::new(extensions);
    extensions.install(&archive, true).unwrap();
    let mut package = {
        let mut catalog = extensions.catalog_mut().unwrap();
        extensions
            .loader()
            .unwrap()
            .load_installed(
                &mut catalog,
                &ExtensionPackageId::try_new("dev.example.pty").unwrap(),
            )
            .unwrap()
    };
    let required = package
        .manifest
        .requires
        .iter()
        .position(|item| item.contract.as_str() == "snowfairy.process.pty")
        .unwrap();
    let contract = package.manifest.requires.remove(required);
    assert!(!declares_pty_contract(&package));
    package.manifest.requires.insert(required, contract);
    extensions
        .runtime_packages
        .lock()
        .unwrap()
        .insert("dev.example.pty".into(), package);
    let digest = extensions
        .capabilities("dev.example.pty")
        .unwrap()
        .manifest_digest;
    let broker = Arc::new(crate::extension_pty::PtyBroker::new(extensions));
    let spawn = serde_json::json!({"program":"cmd.exe", "args":["/D", "/C", "ping -n 60 127.0.0.1 >nul"],
        "env":{}, "cwd": state.path().to_string_lossy(), "size":{"columns":80,"rows":24}});
    assert!(
        broker
            .call("dev.example.pty", "pty.v1.spawn", spawn.clone())
            .is_err()
    );
    assert!(
        broker
            .set_approval("dev.example.pty", true, &"a".repeat(64))
            .is_err()
    );
    broker
        .set_approval("dev.example.pty", true, &digest)
        .unwrap();
    assert!(
        broker
            .call(
                "dev.example.pty",
                "process.info.v1.get",
                serde_json::Value::Null
            )
            .is_err()
    );
    let id = broker
        .call("dev.example.pty", "pty.v1.spawn", spawn)
        .unwrap();
    broker
        .call(
            "dev.example.pty",
            "pty.v1.attach",
            serde_json::json!({"id":id}),
        )
        .unwrap();
    assert!(broker.active_in(state.path()).unwrap());
    // 初期出力を読み切り、次の read を待機させる。
    let mut offset = 0;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let output = broker
            .call(
                "dev.example.pty",
                "pty.v1.read",
                serde_json::json!({
                    "id": id, "offset": offset, "max_bytes": 4096, "timeout_ms": 150
                }),
            )
            .unwrap();
        offset = output["next"].as_u64().unwrap();
        if output["bytes"].as_array().unwrap().is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "PTY output did not settle"
        );
    }
    let (sent, received) = std::sync::mpsc::channel();
    let waiting = Arc::clone(&broker);
    let waiting_id = id.clone();
    let reader = std::thread::spawn(move || {
        let result = waiting.call(
            "dev.example.pty",
            "pty.v1.read",
            serde_json::json!({
                "id": waiting_id, "offset": offset, "max_bytes": 4096, "timeout_ms": 1000
            }),
        );
        sent.send(result).unwrap();
    });
    assert!(
        matches!(
            received.recv_timeout(std::time::Duration::from_millis(100)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ),
        "read did not wait"
    );
    broker
        .set_approval("dev.example.pty", false, &digest)
        .unwrap();
    assert!(
        received
            .recv_timeout(std::time::Duration::from_secs(3))
            .unwrap()
            .is_err()
    );
    reader.join().unwrap();
    assert!(!broker.active_in(state.path()).unwrap());
    assert!(
        broker
            .call(
                "dev.example.pty",
                "pty.v1.attach",
                serde_json::json!({"id":id})
            )
            .is_err()
    );
    assert!(
        broker
            .set_approval("dev.example.pty", true, &"a".repeat(64))
            .is_err()
    );
    broker
        .set_approval("dev.example.pty", true, &digest)
        .unwrap();
    assert!(
        broker
            .call(
                "dev.example.pty",
                "pty.v1.attach",
                serde_json::json!({"id":id})
            )
            .is_err()
    );
}

#[cfg(windows)]
#[test]
#[ignore = "Wasm fixture と拡張ホストの事前ビルドが必要"]
fn approved_wasm_uses_host_pty_and_shutdown_reclaims_it() {
    use host_extension_runtime::supervisor::{ExtensionSupervisor, SupervisorStatus};
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    let _test_lock = PTY_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let component = std::fs::read(
        root.join("target/pty-extension/wasm32-wasip2/debug/example_pty_extension.wasm"),
    )
    .unwrap();
    let executable = root.join("target/debug/lapis-extension-host.exe");
    let state = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::write(source.path().join("extension.wasm"), component).unwrap();
    std::fs::write(source.path().join("extension.json"), serde_json::to_vec(&serde_json::json!({
        "id":"dev.example.pty", "version":"1.0.0",
        "requires":[{"contract":"snowfairy.extension", "minimum":"1.0.0", "maximum":"1.0.0"},
                    {"contract":"snowfairy.extension.lifecycle", "minimum":"1.0.0", "maximum":"1.0.0"},
                    {"contract":"snowfairy.extension.dispatch", "minimum":"1.0.0", "maximum":"1.0.0"},
                    {"contract":"snowfairy.process.pty", "minimum":"1.0.0", "maximum":"1.0.0"}],
        "capabilities":[{"id":"process.pty", "version":"1.0.0"}], "files":["extension.wasm"]
    })).unwrap()).unwrap();
    let archive = state.path().join("fixture.snowfairy");
    let mut command = std::process::Command::new("python");
    command
        .current_dir(&root)
        .args(["-m", "tools.extensions.package"])
        .arg(source.path())
        .arg(&archive)
        .arg("--development");
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000);
    assert!(command.status().unwrap().success());

    let mut extensions = HostExtensions::load_with_development(Some(state.path()), true);
    let mut contracts = HostContracts::current();
    for id in [
        "snowfairy.extension.lifecycle",
        "snowfairy.extension.dispatch",
        "snowfairy.process.pty",
    ] {
        contracts.add_version(
            ContractId::try_new(id).unwrap(),
            semver::Version::new(1, 0, 0),
        );
    }
    extensions.loader = Loader::Ready(
        ExtensionLoader::new(TrustedKeys::repository().unwrap(), contracts)
            .allow_unsigned_local_development(),
    );
    extensions.install(&archive, true).unwrap();
    let (components, _, _, _, failures, _) = extensions.startup_components();
    assert!(failures.is_empty(), "{failures:?}");
    let digest = extensions
        .capabilities("dev.example.pty")
        .unwrap()
        .manifest_digest;
    let workspace_roots = Arc::new(std::sync::Mutex::new(std::collections::HashMap::from([(
        state.path().canonicalize().unwrap(),
        protocol_wire::WorkspaceId::try_new("host").unwrap(),
    )])));
    let broker = Arc::new(crate::extension_pty::PtyBroker::with_workspaces(
        Arc::new(extensions),
        workspace_roots,
    ));
    let wait_for_running = |supervisor: &ExtensionSupervisor| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match supervisor.status() {
                SupervisorStatus::Running { active, failed, .. } => return (active, failed),
                SupervisorStatus::Stopped { reason } => panic!("{reason}"),
                SupervisorStatus::Starting => {}
            }
            assert!(Instant::now() < deadline, "extension host did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let denied = ExtensionSupervisor::start_with_handler(
        executable.clone(),
        components.clone(),
        Some(broker.clone()),
    );
    let (active, failed) = wait_for_running(&denied);
    assert_eq!(active, ["dev.example.pty"]);
    assert!(failed.is_empty());
    assert!(
        denied
            .dispatch_host_internal("dev.example.pty", "example.spawn", "{}")
            .is_err()
    );
    assert_eq!(broker.session_count("dev.example.pty"), 0);
    drop(denied);
    assert!(
        broker
            .set_approval("dev.example.pty", true, &"a".repeat(64))
            .is_err()
    );
    broker
        .set_approval("dev.example.pty", true, &digest)
        .unwrap();
    let supervisor =
        ExtensionSupervisor::start_with_handler(executable, components, Some(broker.clone()));
    let (active, failed) = wait_for_running(&supervisor);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(active, ["dev.example.pty"]);
    assert_eq!(
        supervisor
            .dispatch_host_internal("dev.example.pty", "example.spawn", "{}")
            .unwrap(),
        "spawned"
    );
    assert_eq!(broker.session_count("dev.example.pty"), 1);
    drop(supervisor);
    assert_eq!(broker.session_count("dev.example.pty"), 0);
}
