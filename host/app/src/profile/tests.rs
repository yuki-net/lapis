use super::*;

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

/// 招待は pairing token だけを受け付ける。token を持たない招待は読めない。
#[test]
fn invitation_without_pairing_token_is_rejected() {
    let state = tempfile::tempdir().unwrap();
    let path = state.path().join("invite.json");
    write_invitation(
        &path,
        &invitation("127.0.0.1:4443", vec![1, 2, 3], Vec::new()),
    )
    .unwrap();
    assert!(read_invitation(&path).is_err());
    assert!(open_host_file(&path, &state.path().join("profiles")).is_err());
}

/// profile の保存先 key は address・server name・certificate で決まる。
/// 別の Host（証明書が違う）の招待は別 profile になるため、既存 profile へ流用できない。
#[test]
fn profile_key_binds_the_host_identity() {
    let address: std::net::SocketAddr = "127.0.0.1:4443".parse().unwrap();
    let base = profile_key(address, "localhost", "workspace-1", &[1, 2, 3]).unwrap();
    assert_eq!(
        base,
        profile_key(address, "localhost", "workspace-1", &[1, 2, 3]).unwrap()
    );
    assert_ne!(
        base,
        profile_key(address, "localhost", "workspace-1", &[4, 5, 6]).unwrap(),
        "証明書が違う Host は別の profile key になる"
    );
    assert_ne!(
        base,
        profile_key(address, "other-host", "workspace-1", &[1, 2, 3]).unwrap()
    );
    assert_ne!(
        base,
        profile_key(
            "127.0.0.1:4444".parse().unwrap(),
            "localhost",
            "workspace-1",
            &[1, 2, 3]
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
    let key = profile_key(address, "localhost", "workspace-1", &certificate).unwrap();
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
