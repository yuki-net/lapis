use super::*;

fn record(id: &str) -> StoredCredential {
    StoredCredential {
        id: id.to_owned(),
        client_id: "client-1".to_owned(),
        workspace_id: Some("workspace-1".to_owned()),
        capabilities: vec!["workspace.sync".to_owned()],
        digest: "digest".to_owned(),
        expires_at: 42,
    }
}

#[test]
fn credentials_round_trip_through_sqlite() {
    let mut store = CredentialStore::open_in_memory().unwrap();
    store.replace_all(&[record("a"), record("b")]).unwrap();

    let loaded = store.load().unwrap();

    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0], record("a"));
    assert_eq!(loaded[1], record("b"));
}

#[test]
fn distant_expiration_does_not_wrap_into_an_expired_value() {
    let mut store = CredentialStore::open_in_memory().unwrap();
    let mut credential = record("long-lived");
    credential.expires_at = u64::MAX;
    store.replace_all(&[credential]).unwrap();
    assert_eq!(store.load().unwrap()[0].expires_at, i64::MAX as u64);
}

#[test]
fn switchable_credentials_round_trip_without_a_workspace() {
    let mut store = CredentialStore::open_in_memory().unwrap();
    let mut switchable = record("switchable");
    switchable.workspace_id = None;
    store.replace_all(&[switchable.clone()]).unwrap();

    assert_eq!(store.load().unwrap(), vec![switchable]);
}

#[test]
fn legacy_not_null_workspace_column_is_migrated() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("credentials.sqlite3");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE credentials (
                        id TEXT PRIMARY KEY NOT NULL,
                        client_id TEXT NOT NULL,
                        workspace_id TEXT NOT NULL,
                        capabilities TEXT NOT NULL,
                        digest TEXT NOT NULL,
                        expires_at INTEGER NOT NULL
                    );",
            )
            .unwrap();
        connection
                .execute(
                    "INSERT INTO credentials VALUES ('legacy', 'client-1', 'workspace-1', '[]', 'digest', 42)",
                    [],
                )
                .unwrap();
    }

    let mut store = CredentialStore::open(&path).unwrap();
    let mut switchable = record("switchable");
    switchable.workspace_id = None;
    store.replace_all(&[switchable.clone()]).unwrap();

    assert_eq!(store.load().unwrap(), vec![switchable]);
}

#[test]
fn replace_all_removes_missing_credentials() {
    let mut store = CredentialStore::open_in_memory().unwrap();
    store.replace_all(&[record("a"), record("b")]).unwrap();
    store.replace_all(&[record("b")]).unwrap();

    let loaded = store.load().unwrap();

    assert_eq!(loaded, vec![record("b")]);
}

#[cfg(unix)]
#[test]
fn credentials_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("credentials.sqlite3");

    let _store = CredentialStore::open(&path).unwrap();

    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn credentials_persist_across_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("credentials.sqlite3");
    {
        let mut store = CredentialStore::open(&path).unwrap();
        store.replace_all(&[record("persisted")]).unwrap();
    }

    let store = CredentialStore::open(&path).unwrap();

    assert_eq!(store.load().unwrap(), vec![record("persisted")]);
}

fn device(id: &str, client_id: &str, status: DeviceStatus) -> StoredDevice {
    StoredDevice {
        id: id.to_owned(),
        client_id: client_id.to_owned(),
        name: "Snowfairy Web".to_owned(),
        kind: "web".to_owned(),
        status,
        created_at: 10,
        last_seen_at: 20,
        approved_at: (status == DeviceStatus::Approved).then_some(30),
        revoked_at: (status == DeviceStatus::Revoked).then_some(40),
    }
}

#[test]
fn devices_round_trip_through_sqlite() {
    let mut store = CredentialStore::open_in_memory().unwrap();
    let devices = [
        device("device-a", "client-a", DeviceStatus::Pending),
        device("device-b", "client-b", DeviceStatus::Approved),
        device("device-c", "client-c", DeviceStatus::Revoked),
    ];
    store.replace_devices(&devices).unwrap();

    assert_eq!(store.load_devices().unwrap(), devices);
}

#[test]
fn replace_auth_replaces_credentials_and_devices_together() {
    let mut store = CredentialStore::open_in_memory().unwrap();
    store
        .replace_devices(&[device("old", "old", DeviceStatus::Pending)])
        .unwrap();
    store
        .replace_auth(
            &[record("credential")],
            &[device("new", "new", DeviceStatus::Approved)],
        )
        .unwrap();

    assert_eq!(store.load().unwrap(), vec![record("credential")]);
    assert_eq!(
        store.load_devices().unwrap(),
        vec![device("new", "new", DeviceStatus::Approved)]
    );
}

#[test]
fn devices_persist_across_reopen() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("credentials.sqlite3");
    let expected = device("persisted", "client", DeviceStatus::Approved);
    {
        let mut store = CredentialStore::open(&path).unwrap();
        store
            .replace_devices(std::slice::from_ref(&expected))
            .unwrap();
    }

    let store = CredentialStore::open(&path).unwrap();

    assert_eq!(store.load_devices().unwrap(), vec![expected]);
}
