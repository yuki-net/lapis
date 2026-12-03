use std::{
    fs, io,
    process::{Command, Stdio},
    sync::Mutex,
};

use host_remote::{AuthPersistence, StoredCredential};
use zeroize::Zeroizing;

use super::process::{HostLease, host_record_active, process_started_at, record_process_matches};
use super::{LOCAL_KEY, LocalHosts, ManagedAuthPersistence, Record};

#[test]
fn managed_auth_saves_remote_credentials_without_bootstrap_credential() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("managed-auth.sqlite3");
    let persistence = ManagedAuthPersistence {
        store: Mutex::new(host_platform::CredentialStore::open(&path).unwrap()),
        bootstrap_client: "desktop-bootstrap".into(),
    };
    let credential = |client: &str| StoredCredential {
        id: format!("credential-{client}"),
        client_id: client.into(),
        workspace_id: None,
        capabilities: vec![],
        digest: "digest".into(),
        expires_at: u64::MAX,
    };
    persistence
        .save(&[credential("desktop-bootstrap"), credential("web")], &[])
        .unwrap();
    drop(persistence);
    let store = host_platform::CredentialStore::open(&path).unwrap();
    let saved = store.load().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].client_id, "web");
    assert_eq!(saved[0].expires_at, i64::MAX as u64);
}

fn record() -> Record {
    Record {
        version: 1,
        key: LOCAL_KEY.to_owned(),
        pid: std::process::id(),
        started_at: process_started_at(std::process::id()).unwrap(),
        managed_lease: false,
        address: "127.0.0.1:1".parse().unwrap(),
        server_name: "snowfairy-host".to_owned(),
        label: "test".to_owned(),
        host_id: None,
        certificate: Vec::new(),
        workspace: "test".to_owned(),
        client: "test".to_owned(),
        credential: Some("00000000000000000000000000000000".to_owned()),
        secret: Some(vec![0; 32]),
        id_token: None,
    }
}

#[test]
fn bootstrap_error_prefix_is_preserved() {
    let error = match super::storage::parse_bootstrap("error: OIDC設定エラー: JWKSを読めません\n")
    {
        Ok(_) => panic!("error line must fail"),
        Err(error) => error,
    };
    assert!(error.to_string().contains("OIDC設定エラー"));
    assert!(!error.to_string().contains("起動情報が一致しません"));
}

#[test]
fn reused_pid_is_not_the_recorded_host() {
    let mut record = record();
    assert!(record.started_at.is_some());
    assert!(record_process_matches(&record).unwrap());
    record.started_at = Some("previous-process".to_owned());
    assert!(!record_process_matches(&record).unwrap());
    record.started_at = None;
    assert!(record_process_matches(&record).is_err());
}

#[test]
fn process_owned_lease_recovers_without_querying_a_reused_pid() {
    let directory = tempfile::tempdir().unwrap();
    let lease = HostLease::acquire(directory.path()).unwrap();
    // Linuxのfork/dupと同じく、所有者以外にも同じopen file descriptionを保持する。
    let inherited = lease.0.try_clone().unwrap();
    let mut record = record();
    record.managed_lease = true;
    record.started_at = None;
    record.pid = u32::MAX;
    assert!(host_record_active(&record, directory.path()).unwrap());
    assert!(HostLease::acquire(directory.path()).is_err());
    drop(lease);
    assert!(!host_record_active(&record, directory.path()).unwrap());
    let next_owner = HostLease::acquire(directory.path()).unwrap();
    assert!(host_record_active(&record, directory.path()).unwrap());
    drop(inherited);
    assert!(host_record_active(&record, directory.path()).unwrap());
    drop(next_owner);
    assert!(!host_record_active(&record, directory.path()).unwrap());
}

#[test]
fn only_a_stale_process_identity_allows_bootstrap() {
    let state = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = state.path().join("local-v1.host");
    let mut record = record();
    let hosts = LocalHosts::new(
        state.path().join("missing-executable"),
        state.path().to_owned(),
    );
    record.config().unwrap();
    let save = |record: &Record| {
        let plaintext = Zeroizing::new(serde_json::to_vec(record).unwrap());
        let encrypted = host_platform::protect(&plaintext, LOCAL_KEY.as_bytes(), false).unwrap();
        fs::write(&path, &encrypted).unwrap();
        encrypted
    };
    let original = save(&record);
    assert!(hosts.config(root.path()).is_err());
    assert_eq!(fs::read(&path).unwrap().as_slice(), original.as_slice());
    record.started_at = Some("previous-process".to_owned());
    let stale = save(&record);
    let error = hosts.config(root.path()).err().unwrap();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(fs::read(&path).unwrap().as_slice(), stale.as_slice());
}

#[test]
fn terminated_process_has_no_live_identity() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    child.wait().unwrap();
    assert!(process_started_at(pid).unwrap().is_none());
}
