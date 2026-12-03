use super::state::select_state_directory;
use super::*;

#[test]
fn relative_local_host_is_resolved_from_the_launch_directory() {
    let cwd = std::env::current_dir().unwrap();
    let temp = tempfile::tempdir_in(&cwd).unwrap();
    let host = temp.path().join("host.exe");
    std::fs::write(&host, "fixture").unwrap();
    let args = [
        OsString::from("snowfairy"),
        OsString::from("--local-host-executable"),
        host.strip_prefix(&cwd).unwrap().as_os_str().to_owned(),
    ];
    assert_eq!(
        local_host_executable(&args).unwrap(),
        Some(host.canonicalize().unwrap())
    );
}

#[test]
fn explicit_local_host_is_resolved_without_sibling_binary_or_cwd_changes() {
    let temp = tempfile::tempdir().unwrap();
    let host = temp.path().join("Host with spaces.exe");
    std::fs::write(&host, "fixture").unwrap();
    let args = [
        OsString::from("snowfairy"),
        OsString::from("--local-host-executable"),
        host.into_os_string(),
    ];
    assert_eq!(
        local_host_executable(&args).unwrap(),
        Some(
            temp.path()
                .join("Host with spaces.exe")
                .canonicalize()
                .unwrap()
        )
    );
    assert!(
        local_host_executable(&["snowfairy".into()])
            .unwrap()
            .is_none()
    );
    assert!(local_host_executable(&args[..2]).is_err());
    std::fs::remove_file(&args[2]).unwrap();
    assert!(
        local_host_executable(&args)
            .unwrap_err()
            .to_string()
            .contains("Local Host")
    );
    std::fs::create_dir(&args[2]).unwrap();
    assert!(local_host_executable(&args).is_err());
}

#[test]
fn local_host_directory_can_be_separated_from_desktop_state() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path().join("state");
    let session = temp.path().join("session-hosts");
    let args = [
        OsString::from("snowfairy"),
        OsString::from("--local-host-directory"),
        session.as_os_str().to_owned(),
    ];
    assert_eq!(local_hosts_directory(&args, &state).unwrap(), session);
    assert_eq!(
        local_hosts_directory(&[OsString::from("snowfairy")], &state).unwrap(),
        state.join("hosts")
    );
    assert!(
        local_hosts_directory(
            &[
                OsString::from("snowfairy"),
                OsString::from("--local-host-directory")
            ],
            &state
        )
        .is_err()
    );
}
#[test]
fn explicit_worktree_state_keeps_settings_and_hosts_separate() {
    let temp = tempfile::tempdir().unwrap();
    let first = temp.path().join("first worktree/target/dev-state");
    let second = temp.path().join("second worktree/target/dev-state");
    for directory in [&first, &second] {
        let arguments = [
            OsString::from("snowfairy"),
            OsString::from("--state-directory"),
            directory.as_os_str().to_owned(),
        ];
        let startup = Startup::open(&arguments).unwrap().unwrap();
        assert_eq!(startup.directory, *directory);
        assert_eq!(startup.connector_directory, *directory);
        let settings =
            app_persistence::LocalUserSettingsRepository::in_directory(&startup.directory);
        let settings = client_state::SettingsSession::load(std::sync::Arc::new(settings)).unwrap();
        if directory == &first {
            settings.set_theme("snowfairy.white".into()).unwrap();
        } else {
            assert_eq!(settings.settings().theme(), "snowfairy.dark");
        }
    }
    assert!(first.join("settings.json").is_file());
    assert!(!second.join("settings.json").exists());
}

#[test]
fn legacy_drafts_conversations_and_settings_keep_their_original_directory() {
    let temp = tempfile::tempdir().unwrap();
    let preferred = temp.path().join("state");
    let legacy = temp.path().join("legacy");
    assert_eq!(
        select_state_directory(&preferred, &legacy).unwrap(),
        preferred
    );
    std::fs::create_dir(&legacy).unwrap();
    for name in [
        "session-v1.txt",
        "conversations-v1.json",
        "settings-v1.json",
    ] {
        let file = legacy.join(name);
        std::fs::write(&file, "unsaved state").unwrap();
        assert_eq!(select_state_directory(&preferred, &legacy).unwrap(), legacy);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "unsaved state");
        assert!(!preferred.exists());
        std::fs::remove_file(file).unwrap();
    }
    std::fs::write(legacy.join("session-v1.txt"), "old draft").unwrap();
    std::fs::create_dir(&preferred).unwrap();
    std::fs::write(preferred.join("session-v1.txt"), "new draft").unwrap();
    assert_eq!(
        select_state_directory(&preferred, &legacy).unwrap(),
        preferred
    );
    assert_eq!(
        std::fs::read_to_string(legacy.join("session-v1.txt")).unwrap(),
        "old draft"
    );
    assert_eq!(
        std::fs::read_to_string(preferred.join("session-v1.txt")).unwrap(),
        "new draft"
    );
    assert_eq!(select_state_directory(&legacy, &legacy).unwrap(), legacy);
}
#[test]
fn missing_connection_paths_are_rejected() {
    let arguments = ["snowfairy", "--host", "--workspace", "repo"].map(OsString::from);
    assert!(option(&arguments, "--host").is_err());
    assert_eq!(option(&arguments, "--workspace").unwrap().unwrap(), "repo");
    assert!(option(&arguments, "--state-directory").unwrap().is_none());
}

#[test]
fn repeated_options_use_the_last_value() {
    let arguments = [
        "snowfairy",
        "--state-directory",
        "default-state",
        "--state-directory",
        "explicit-state",
    ]
    .map(OsString::from);
    assert_eq!(
        option(&arguments, "--state-directory").unwrap().unwrap(),
        "explicit-state"
    );
}
