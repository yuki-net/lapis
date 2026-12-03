use super::support::*;

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn native_startup_requires_signed_compatible_image_and_respects_disable() {
    check_native_package(b"fixture native image", false);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
#[ignore = "native extension fixture と拡張ホストの事前ビルドが必要"]
fn signed_native_package_runs_in_extension_host() {
    let _test_lock = PTY_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let image =
        std::fs::read(root.join("target/native-extension/debug/snowfairy_native_example.dll"))
            .unwrap();
    check_native_package(&image, true);
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn check_native_package(image: &[u8], run_worker: bool) {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use ed25519_dalek::{Signer as _, SigningKey};
    use sha2::Digest as _;
    use std::io::Write as _;

    fn canonical(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(object) => {
                let mut keys: Vec<_> = object.keys().collect();
                keys.sort();
                let mut sorted = serde_json::Map::new();
                for key in keys {
                    sorted.insert(key.clone(), canonical(&object[key]));
                }
                serde_json::Value::Object(sorted)
            }
            serde_json::Value::Array(values) => {
                serde_json::Value::Array(values.iter().map(canonical).collect())
            }
            value => value.clone(),
        }
    }

    let state = tempfile::tempdir().unwrap();
    let key = SigningKey::from_bytes(&[11; 32]);
    let registry = serde_json::json!({"schema":1,"keys":{"test":STANDARD.encode(key.verifying_key().to_bytes())}});
    let keys = TrustedKeys::parse(&serde_json::to_vec(&registry).unwrap()).unwrap();
    let mut contracts = HostContracts::current();
    for name in [
        host_extension_runtime::LIFECYCLE_CONTRACT,
        host_extension_runtime::DISPATCH_CONTRACT,
        host_extension_runtime::NATIVE_ABI_CONTRACT,
    ] {
        contracts.add_version(
            ContractId::try_new(name).unwrap(),
            semver::Version::new(1, 0, 0),
        );
    }
    let mut extensions = HostExtensions::load_with_development(Some(state.path()), true);
    extensions.loader =
        Loader::Ready(ExtensionLoader::new(keys, contracts).allow_unsigned_local_development());
    for (id, signed) in [
        ("dev.example.signed", true),
        ("dev.example.unsigned", false),
    ] {
        let requires: Vec<_> = [
            host_extension_runtime::LIFECYCLE_CONTRACT,
            host_extension_runtime::DISPATCH_CONTRACT,
            host_extension_runtime::NATIVE_ABI_CONTRACT,
        ]
        .into_iter()
        .map(
            |contract| serde_json::json!({"contract":contract,"minimum":"1.0.0","maximum":"1.0.0"}),
        )
        .collect();
        let mut manifest = serde_json::json!({"schema":1,"kind":"extension","id":id,"version":"1.0.0","requires":requires,
            "files":[{"path":"native/windows-x86_64.dll","sha256":format!("{:x}", sha2::Sha256::digest(image))}]});
        if signed {
            manifest["key_id"] = "test".into();
            let signature = key.sign(&serde_json::to_vec(&canonical(&manifest)).unwrap());
            manifest["signature"] = STANDARD.encode(signature.to_bytes()).into();
        }
        let path = state.path().join(format!("{id}.snowfairy"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("manifest.json", options).unwrap();
        zip.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zip.start_file("native/windows-x86_64.dll", options)
            .unwrap();
        zip.write_all(image).unwrap();
        zip.finish().unwrap();
        extensions.install(&path, true).unwrap();
    }
    let (_, _, _, _, failures, native) = extensions.startup_components();
    assert_eq!(native.len(), 1);
    assert_eq!(native[0].id, "dev.example.signed");
    assert!(failures.contains_key("dev.example.unsigned"));
    if run_worker {
        use host_extension_runtime::supervisor::{
            ExtensionSupervisor, HostCallHandler, SupervisorStatus,
        };
        use std::{
            sync::Arc,
            time::{Duration, Instant},
        };
        struct Handler;
        impl HostCallHandler for Handler {
            fn call(
                &self,
                _: &str,
                method: &str,
                payload: serde_json::Value,
            ) -> Result<serde_json::Value, String> {
                if method != "echo.v1.echo" {
                    return Err("unknown method".into());
                }
                Ok(payload)
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // 上の package はテスト鍵で署名し、loader が署名と image を照合した。
        let supervisor = unsafe {
            ExtensionSupervisor::start_with_verified_native(
                root.join("target/debug/lapis-extension-host.exe"),
                vec![],
                native,
                Some(Arc::new(Handler)),
            )
        };
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match supervisor.status() {
                SupervisorStatus::Running { active, failed, .. } => {
                    assert!(failed.is_empty(), "{failed:?}");
                    assert_eq!(active, ["dev.example.signed"]);
                    break;
                }
                SupervisorStatus::Stopped { reason } => panic!("{reason}"),
                SupervisorStatus::Starting => {}
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        let echo = supervisor
            .dispatch_host_internal(
                "dev.example.signed",
                "echo.v1.echo",
                r#"{"value":"round-trip"}"#,
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&echo).unwrap()["value"],
            "round-trip"
        );
    }
    extensions.set_enabled("dev.example.signed", false).unwrap();
    assert!(extensions.declares_dispatch("dev.example.signed").unwrap());
    let (_, _, _, _, _, native) = extensions.startup_components();
    assert!(native.is_empty());
    assert!(extensions.declares_dispatch("dev.example.signed").is_err());
}
