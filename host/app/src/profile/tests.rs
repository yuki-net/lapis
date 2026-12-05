use super::*;

#[test]
fn oidc_profile_is_protected_and_reloads_with_the_id_token() {
    let state = tempfile::tempdir().unwrap();
    let profiles = state.path().join("profiles");
    let (_, root, path) = write_oidc_profile(
        &profiles,
        OidcProfile {
            address: "127.0.0.1:1".parse().unwrap(),
            server_name: "snowfairy-host".to_owned(),
            certificate: vec![1, 2, 3],
            workspace_id: "workspace-1".to_owned(),
            name: "Remote".to_owned(),
            host_id: None,
            client: "desktop-1".to_owned(),
            account: "alice".to_owned(),
            id_token: "id-token".to_owned(),
        },
    )
    .unwrap();
    assert!(path.is_file());
    assert!(
        path.file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("oidc-")
    );

    let key = path.file_stem().unwrap().to_str().unwrap();
    let plaintext = protect(&fs::read(&path).unwrap(), key.as_bytes(), true).unwrap();
    let record: Record = serde_json::from_slice(&plaintext).unwrap();
    assert_eq!(record.id_token.as_deref(), Some("id-token"));
    assert!(record.credential.is_none());
    assert!(record.secret.is_none());
    #[cfg(windows)]
    assert_ne!(fs::read(&path).unwrap().first(), Some(&b'{'));

    let (_, restored_root, restored_path) = open_host_file(&path, &profiles).unwrap();
    assert_eq!(root, restored_root);
    assert_eq!(path, restored_path);
}

#[test]
fn oidc_profile_does_not_replace_a_credential_profile() {
    let state = tempfile::tempdir().unwrap();
    let profiles = state.path().join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    let address = "127.0.0.1:1".parse().unwrap();
    let certificate = vec![1, 2, 3];
    let key = profile_key(
        "remote",
        address,
        "snowfairy-host",
        "workspace-1",
        &certificate,
        None,
    )
    .unwrap();
    let credential = Record {
        version: 1,
        key,
        pid: 0,
        started_at: None,
        managed_lease: false,
        address,
        server_name: "snowfairy-host".to_owned(),
        label: "Remote".to_owned(),
        host_id: None,
        certificate: certificate.clone(),
        workspace: "workspace-1".to_owned(),
        client: "desktop-1".to_owned(),
        credential: Some("00000000000000000000000000000000".to_owned()),
        secret: Some(vec![1; 32]),
        id_token: None,
    };
    let credential_path = write_profile(&profiles, &credential).unwrap();
    let (_, _, oidc_path) = write_oidc_profile(
        &profiles,
        OidcProfile {
            address,
            server_name: "snowfairy-host".to_owned(),
            certificate,
            workspace_id: "workspace-1".to_owned(),
            name: "Remote".to_owned(),
            host_id: None,
            client: "desktop-1".to_owned(),
            account: "alice".to_owned(),
            id_token: "id-token".to_owned(),
        },
    )
    .unwrap();
    assert_ne!(credential_path, oidc_path);
    assert!(credential_path.is_file());
    assert!(oidc_path.is_file());
}

#[test]
fn oidc_profiles_are_separated_by_account() {
    let state = tempfile::tempdir().unwrap();
    let profiles = state.path().join("profiles");
    let write = |account: &str, id_token: &str| {
        write_oidc_profile(
            &profiles,
            OidcProfile {
                address: "127.0.0.1:1".parse().unwrap(),
                server_name: "snowfairy-host".to_owned(),
                certificate: vec![1, 2, 3],
                workspace_id: "workspace-1".to_owned(),
                name: "Remote".to_owned(),
                host_id: None,
                client: "desktop-1".to_owned(),
                account: account.to_owned(),
                id_token: id_token.to_owned(),
            },
        )
        .unwrap()
        .2
    };
    let alice = write("alice", "id-token-1");
    let bob = write("bob", "id-token-2");
    assert_ne!(alice, bob);
    assert!(alice.is_file());
    assert!(bob.is_file());

    let alice_updated = write("alice", "id-token-3");
    assert_eq!(alice, alice_updated);
}

#[test]
fn empty_oidc_account_is_rejected() {
    let state = tempfile::tempdir().unwrap();
    let result = write_oidc_profile(
        state.path(),
        OidcProfile {
            address: "127.0.0.1:1".parse().unwrap(),
            server_name: "snowfairy-host".to_owned(),
            certificate: Vec::new(),
            workspace_id: "workspace-1".to_owned(),
            name: "Remote".to_owned(),
            host_id: None,
            client: "desktop-1".to_owned(),
            account: String::new(),
            id_token: "id-token".to_owned(),
        },
    );
    let Err(error) = result else {
        panic!("empty account must be rejected");
    };
    assert!(error.to_string().contains("account"));
}

#[test]
fn oversized_oidc_profile_is_rejected() {
    let state = tempfile::tempdir().unwrap();
    let result = write_oidc_profile(
        state.path(),
        OidcProfile {
            address: "127.0.0.1:1".parse().unwrap(),
            server_name: "snowfairy-host".to_owned(),
            certificate: Vec::new(),
            workspace_id: "workspace-1".to_owned(),
            name: "Remote".to_owned(),
            host_id: None,
            client: "desktop-1".to_owned(),
            account: "alice".to_owned(),
            id_token: "a".repeat(200 * 1024),
        },
    );
    let Err(error) = result else {
        panic!("oversized profile must be rejected");
    };
    assert!(error.to_string().contains("上限"));
}

#[test]
fn oidc_invitation_without_token_is_readable_but_not_pairing_input() {
    let state = tempfile::tempdir().unwrap();
    let path = state.path().join("oidc.json");
    let invitation = HostInvitation {
        version: 1,
        address: "127.0.0.1:1".parse().unwrap(),
        server_name: "snowfairy-host".to_owned(),
        certificate: vec![1, 2, 3],
        workspace_id: "workspace-1".to_owned(),
        name: "Remote".to_owned(),
        host_name: "workstation".to_owned(),
        token: Vec::new(),
    };
    write_invitation(&path, &invitation).unwrap();
    let read = read_invitation(&path).unwrap();
    assert!(read.token.is_empty());

    let result = open_host_file(&path, &state.path().join("profiles"));
    let Err(error) = result else {
        panic!("OIDC invitation must not be paired");
    };
    assert!(error.to_string().contains("OIDC"));
}

#[test]
fn empty_oidc_token_is_rejected() {
    let state = tempfile::tempdir().unwrap();
    let result = write_oidc_profile(
        state.path(),
        OidcProfile {
            address: "127.0.0.1:1".parse().unwrap(),
            server_name: "snowfairy-host".to_owned(),
            certificate: Vec::new(),
            workspace_id: "workspace-1".to_owned(),
            name: "Remote".to_owned(),
            host_id: None,
            client: "desktop-1".to_owned(),
            account: "alice".to_owned(),
            id_token: String::new(),
        },
    );
    let Err(error) = result else {
        panic!("empty ID Token must be rejected");
    };
    assert!(error.to_string().contains("ID Token"));
}

fn invitation(address: &str, certificate: Vec<u8>, token: Vec<u8>) -> HostInvitation {
    HostInvitation {
        version: 1,
        address: address.parse().unwrap(),
        server_name: "localhost".to_owned(),
        certificate,
        workspace_id: "workspace-1".to_owned(),
        name: "RemoteProject".to_owned(),
        host_name: "workstation".to_owned(),
        token,
    }
}

/// 招待ファイルは create_new で 1 回だけ書ける。既存ファイルへの上書きは拒否。
#[test]
fn write_invitation_is_exclusive_and_never_overwrites() {
    let state = tempfile::tempdir().unwrap();
    let path = state.path().join("invite.json");
    let first = invitation("127.0.0.1:4443", vec![1, 2, 3], vec![9; 32]);
    write_invitation(&path, &first).unwrap();
    let second = invitation("127.0.0.1:4443", vec![1, 2, 3], vec![8; 32]);
    assert!(
        write_invitation(&path, &second).is_err(),
        "使用済みの招待ファイルを別の招待で上書きしてはいけない"
    );
    assert_eq!(read_invitation(&path).unwrap().token, vec![9; 32]);
}

/// profile の保存先 key は address・server name・certificate で決まる。
/// 別の Host（証明書が違う）の招待は別 profile になるため、既存 profile へ流用できない。
#[test]
fn profile_key_binds_the_host_identity() {
    let address: std::net::SocketAddr = "127.0.0.1:4443".parse().unwrap();
    let base = profile_key(
        "remote",
        address,
        "localhost",
        "workspace-1",
        &[1, 2, 3],
        None,
    )
    .unwrap();
    assert_eq!(
        base,
        profile_key(
            "remote",
            address,
            "localhost",
            "workspace-1",
            &[1, 2, 3],
            None
        )
        .unwrap()
    );
    assert_ne!(
        base,
        profile_key(
            "remote",
            address,
            "localhost",
            "workspace-1",
            &[4, 5, 6],
            None
        )
        .unwrap(),
        "証明書が違う Host は別の profile key になる"
    );
    assert_ne!(
        base,
        profile_key(
            "remote",
            address,
            "other-host",
            "workspace-1",
            &[1, 2, 3],
            None
        )
        .unwrap()
    );
    assert_ne!(
        base,
        profile_key(
            "remote",
            "127.0.0.1:4444".parse().unwrap(),
            "localhost",
            "workspace-1",
            &[1, 2, 3],
            None
        )
        .unwrap()
    );
}

/// 保護済み profile は平文で書かれず、壊れた profile は読み込みを拒否する。
#[test]
fn protected_profile_is_encrypted_at_rest_and_corruption_is_rejected() {
    let state = tempfile::tempdir().unwrap();
    let profiles = state.path().join("profiles");
    fs::create_dir_all(&profiles).unwrap();
    let address: std::net::SocketAddr = "127.0.0.1:4443".parse().unwrap();
    let certificate = vec![1, 2, 3];
    let key = profile_key(
        "remote",
        address,
        "localhost",
        "workspace-1",
        &certificate,
        None,
    )
    .unwrap();
    let record = Record {
        version: 1,
        key,
        pid: 0,
        started_at: None,
        managed_lease: false,
        address,
        server_name: "localhost".to_owned(),
        label: "RemoteProject".to_owned(),
        host_id: Some("host-1".to_owned()),
        certificate: certificate.clone(),
        workspace: "workspace-1".to_owned(),
        client: "desktop-1".to_owned(),
        credential: Some("00000000000000000000000000000000".to_owned()),
        secret: Some(vec![7; 32]),
        id_token: None,
    };
    let path = write_profile(&profiles, &record).unwrap();
    let stored = fs::read(&path).unwrap();
    #[cfg(windows)]
    assert_ne!(stored.first(), Some(&b'{'));
    assert!(
        !stored
            .windows(b"RemoteProject".len())
            .any(|window| window == b"RemoteProject"),
        "profile は暗号化されたまま保存される"
    );
    let restored = read_profile(&path).unwrap();
    assert_eq!(restored.client, "desktop-1");
    assert_eq!(restored.host_id.as_deref(), Some("host-1"));

    fs::write(&path, b"corrupt data").unwrap();
    assert!(read_profile(&path).is_err());
    assert!(host_profile_info(&path).is_err());
}
