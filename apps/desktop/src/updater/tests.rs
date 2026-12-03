use super::*;

fn policy(mode: UpdateMode, source: UpdateSource, location: Option<&str>) -> UpdatePolicy {
    UpdatePolicy {
        mode,
        source,
        location: location.map(ToOwned::to_owned),
    }
}

fn verifier() -> Verifier {
    let registry = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../launcher/tests/fixtures/keys.json");
    let raw = std::fs::read(registry).expect("fixture registry");
    Verifier::from_registry(&raw).expect("registry")
}

fn distribution(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../launcher/tests/fixtures")
        .join(name)
}

fn installed(root: &Path, version: &str) {
    let directory = root.join("versions").join(version);
    std::fs::create_dir_all(&directory).expect("versions");
    std::fs::write(
        directory.join("manifest.json"),
        format!(
            r#"{{
  "assets": {{}},
  "breaking": false,
  "generated_at": "2026-11-12T00:00:00Z",
  "key_id": "launcher-fixture",
  "notes_url": "https://example.invalid/releases/v{version}",
  "schema": 1,
  "signature": "AA==",
  "version": "{version}"
}}"#
        ),
    )
    .expect("manifest");
    std::fs::write(
        root.join("current.json"),
        format!("{{\"schema\":1,\"version\":\"{version}\"}}\n"),
    )
    .expect("pointer");
}

#[test]
fn the_policy_keeps_the_source_location_for_folder_and_server() {
    let server = policy(
        UpdateMode::Notify,
        UpdateSource::Server,
        Some("https://example.invalid/snowfairy"),
    );
    assert_eq!(server.mode, UpdateMode::Notify);
    assert!(server.source.uses_location());
    let folder = UpdatePolicy {
        source: UpdateSource::Local,
        ..server
    };
    assert!(folder.source.uses_location());
    let github = policy(UpdateMode::Auto, UpdateSource::Github, None);
    assert!(!github.source.uses_location());
}

#[test]
fn off_checks_nothing() {
    let root = tempfile::tempdir().expect("temp");
    let status = check_once(
        root.path(),
        &policy(UpdateMode::Off, UpdateSource::Local, None),
        &verifier(),
    );
    assert_eq!(status, UpdateStatus::Idle);
    assert!(!root.path().join("staging").exists());
}

#[test]
fn a_missing_source_location_fails_without_blocking() {
    let root = tempfile::tempdir().expect("temp");
    let status = check_once(
        root.path(),
        &policy(UpdateMode::Auto, UpdateSource::Local, None),
        &verifier(),
    );
    assert!(matches!(status, UpdateStatus::Failed { .. }), "{status:?}");
}

#[test]
fn a_new_axis_a_version_is_staged_without_moving_the_pointer() {
    let root = tempfile::tempdir().expect("temp");
    installed(root.path(), "0.1.0-alpha.1");
    let status = check_once(
        root.path(),
        &policy(
            UpdateMode::Auto,
            UpdateSource::Local,
            Some(&distribution("distribution2").to_string_lossy()),
        ),
        &verifier(),
    );
    assert_eq!(
        status,
        UpdateStatus::Staged {
            version: "0.1.0-alpha.2".into(),
            breaking: false
        }
    );
    assert!(
        root.path()
            .join("staging/0.1.0-alpha.2/manifest.json")
            .is_file(),
        "staging に置く"
    );
    // 適用は次の launcher 起動。pointer は動かさない。
    let pointer = std::fs::read_to_string(root.path().join("current.json")).expect("pointer");
    assert!(pointer.contains("0.1.0-alpha.1"), "{pointer}");
}

#[test]
fn the_same_or_older_version_is_not_staged() {
    let root = tempfile::tempdir().expect("temp");
    installed(root.path(), "0.1.0-alpha.2");
    let status = check_once(
        root.path(),
        &policy(
            UpdateMode::Auto,
            UpdateSource::Local,
            Some(&distribution("distribution").to_string_lossy()),
        ),
        &verifier(),
    );
    assert_eq!(status, UpdateStatus::Idle);
    assert!(!root.path().join("staging/0.1.0-alpha.1").exists());
}

#[test]
fn notify_mode_reports_the_version_without_downloading() {
    let root = tempfile::tempdir().expect("temp");
    installed(root.path(), "0.1.0-alpha.1");
    let status = check_once(
        root.path(),
        &policy(
            UpdateMode::Notify,
            UpdateSource::Local,
            Some(&distribution("distribution2").to_string_lossy()),
        ),
        &verifier(),
    );
    assert_eq!(
        status,
        UpdateStatus::Available {
            version: "0.1.0-alpha.2".into(),
            notes_url: "https://example.invalid/releases/v0.1.0-alpha.2".into()
        }
    );
    assert!(!root.path().join("staging").exists());
}

#[test]
fn a_breaking_version_waits_for_consent_and_changes_nothing() {
    let root = tempfile::tempdir().expect("temp");
    installed(root.path(), "0.1.0-alpha.1");
    let status = check_once(
        root.path(),
        &policy(
            UpdateMode::Auto,
            UpdateSource::Local,
            Some(&distribution("distribution-breaking").to_string_lossy()),
        ),
        &verifier(),
    );
    assert!(
        matches!(
            status,
            UpdateStatus::Breaking {
                ref version,
                current_generation: 1,
                ..
            } if version == "0.3.0"
        ),
        "{status:?}"
    );
    assert!(status.awaits_consent());
    // 同意するまで何も download・作成しない。
    assert!(!root.path().join("staging").exists());
    assert!(!root.path().join("data/2").exists());
}

#[test]
fn consenting_stages_the_breaking_version_and_prepares_a_generation() {
    let root = tempfile::tempdir().expect("temp");
    installed(root.path(), "0.1.0-alpha.1");
    app_launcher::record_generation(root.path(), "0.1.0-alpha.1", 1).expect("record");
    std::fs::create_dir_all(root.path().join("data/1")).expect("data");
    let policy = policy(
        UpdateMode::Auto,
        UpdateSource::Local,
        Some(&distribution("distribution-breaking").to_string_lossy()),
    );
    let status = consent_once(root.path(), &policy, &verifier(), "0.3.0");
    assert_eq!(
        status,
        UpdateStatus::Staged {
            version: "0.3.0".into(),
            breaking: true
        }
    );
    assert!(root.path().join("staging/0.3.0/manifest.json").is_file());
    // 同意しただけでは現在世代を進めない。実際に起動したときだけ切り替える。
    assert_eq!(
        app_launcher::read_generation(root.path()).expect("generation"),
        1
    );
    assert_eq!(
        app_launcher::consented_generation(root.path(), "0.3.0").expect("consent"),
        Some(2)
    );
    // 旧世代は残り、旧 version は旧世代で再開できる。
    assert!(root.path().join("data/1").is_dir());
    assert_eq!(
        app_launcher::generation_for(root.path(), "0.1.0-alpha.1").expect("read"),
        Some(1)
    );
    assert_eq!(
        app_launcher::generation_for(root.path(), "0.3.0").expect("read"),
        Some(2)
    );
    // launcher が起動したときに初めて現在世代を進める。
    assert_eq!(
        app_launcher::activate_generation(root.path(), "0.3.0").expect("activate"),
        Some(2)
    );
    assert_eq!(
        app_launcher::read_generation(root.path()).expect("generation"),
        2
    );
}

#[test]
fn a_tampered_distribution_is_never_staged() {
    let root = tempfile::tempdir().expect("temp");
    installed(root.path(), "0.1.0-alpha.1");
    let source = tempfile::tempdir().expect("source");
    for entry in std::fs::read_dir(distribution("distribution2")).expect("fixture") {
        let entry = entry.expect("entry");
        std::fs::copy(entry.path(), source.path().join(entry.file_name())).expect("copy");
    }
    let package = source.path().join("lapis-0.1.0-alpha.2-windows-x86_64.zip");
    let mut bytes = std::fs::read(&package).expect("package");
    bytes[0] ^= 0xff;
    std::fs::write(&package, bytes).expect("tamper");
    let status = check_once(
        root.path(),
        &policy(
            UpdateMode::Auto,
            UpdateSource::Local,
            Some(&source.path().to_string_lossy()),
        ),
        &verifier(),
    );
    assert!(matches!(status, UpdateStatus::Failed { .. }), "{status:?}");
    assert!(!root.path().join("staging").exists());
}

#[test]
fn dismissing_consent_removes_the_unwanted_candidate() {
    let root = tempfile::tempdir().expect("temp");
    let staging = root.path().join("staging/0.3.0");
    std::fs::create_dir_all(&staging).expect("staging");
    let updater = AppUpdater {
        watch: UpdateWatch::new(),
        install_root: root.path().to_owned(),
        settings: Mutex::new(
            SettingsSession::load(std::sync::Arc::new(MemorySettings)).expect("settings"),
        ),
        verifier: verifier(),
        running: Arc::new(AtomicBool::new(false)),
        pending: Arc::new(AtomicBool::new(false)),
        consent: Arc::new(Mutex::new(Some(UpdateStatus::Breaking {
            version: "0.3.0".into(),
            notes_url: "https://example.invalid".into(),
            current_generation: 1,
        }))),
        last_policy: Arc::new(Mutex::new(None)),
        current_policy: Arc::new(Mutex::new(UpdatePolicy {
            mode: UpdateMode::Auto,
            source: UpdateSource::Github,
            location: None,
        })),
    };
    updater.dismiss_consent();
    assert!(!staging.exists());
    assert!(updater.consent().is_none());
    assert_eq!(updater.watch().status(), UpdateStatus::Idle);
}

struct MemorySettings;

impl protocol_types::settings::SettingsRepository for MemorySettings {
    fn load(
        &self,
    ) -> Result<protocol_types::settings::SettingsDocument, protocol_types::settings::SettingsError>
    {
        Ok(protocol_types::settings::SettingsDocument::empty(
            protocol_types::settings::SettingsScope::User,
        ))
    }

    fn save(
        &self,
        _: &protocol_types::settings::SettingsDocument,
    ) -> Result<(), protocol_types::settings::SettingsError> {
        Ok(())
    }
}
