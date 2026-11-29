//! 招待ファイルと保護済み profile のファイル層の純粋ロジックを検証する。
//!
//! かつて `tests/quic.rs` の `invitation_import_is_one_time_and_protected_profile_restores_...`
//! が実接続で検証していた部分のうち、接続を張らずに確かめられるもの。

use std::net::SocketAddr;

use host::{
    HostInvitation, OidcProfile, host_profile_info, read_invitation, write_invitation,
    write_oidc_profile,
};

fn invitation(address: &str, certificate: Vec<u8>, token: Vec<u8>) -> HostInvitation {
    HostInvitation {
        version: 1,
        address: address.parse().unwrap(),
        server_name: "localhost".to_owned(),
        certificate,
        workspace_id: "workspace-1".to_owned(),
        name: "RemoteProject".to_owned(),
        token,
    }
}

fn oidc_profile(certificate: Vec<u8>, account: &str) -> OidcProfile {
    OidcProfile {
        address: SocketAddr::from(([127, 0, 0, 1], 4443)),
        server_name: "localhost".to_owned(),
        certificate,
        workspace_id: "workspace-1".to_owned(),
        name: "RemoteProject".to_owned(),
        host_id: Some("host-1".to_owned()),
        client: "desktop-1".to_owned(),
        account: account.to_owned(),
        id_token: "id-token".to_owned(),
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

/// 保護済み profile は平文で書かれず、壊れた profile は読み込みを拒否する。
#[test]
fn protected_profile_is_encrypted_at_rest_and_corruption_is_rejected() {
    let state = tempfile::tempdir().unwrap();
    let profiles = state.path().join("profiles");
    let (_, _, path) = write_oidc_profile(&profiles, oidc_profile(vec![1, 2, 3], "alice")).unwrap();
    assert!(path.is_file());

    let stored = std::fs::read(&path).unwrap();
    #[cfg(windows)]
    assert_ne!(stored.first(), Some(&b'{'));
    assert!(
        !stored
            .windows(b"RemoteProject".len())
            .any(|window| window == b"RemoteProject"),
        "profile は暗号化されたまま保存される"
    );
    let info = host_profile_info(&path).unwrap();
    assert_eq!(info.name, "RemoteProject");
    assert_eq!(info.host_id.as_deref(), Some("host-1"));

    std::fs::write(&path, b"corrupt data").unwrap();
    assert!(host_profile_info(&path).is_err());
}

/// profile の保存先は Host の同一性（証明書を含む）で決まる。
/// 別の Host（証明書が違う）の招待は既存 profile へ流用できない。
#[test]
fn profile_paths_are_bound_to_the_host_identity() {
    let state = tempfile::tempdir().unwrap();
    let profiles = state.path().join("profiles");
    let first = write_oidc_profile(&profiles, oidc_profile(vec![1, 2, 3], "alice"))
        .unwrap()
        .2;
    let again = write_oidc_profile(&profiles, oidc_profile(vec![1, 2, 3], "alice"))
        .unwrap()
        .2;
    assert_eq!(first, again, "同じ Host なら同じ profile を再利用する");
    let other_host = write_oidc_profile(&profiles, oidc_profile(vec![4, 5, 6], "alice"))
        .unwrap()
        .2;
    assert_ne!(first, other_host, "証明書が違う Host は別の profile になる");
    let other_account = write_oidc_profile(&profiles, oidc_profile(vec![1, 2, 3], "bob"))
        .unwrap()
        .2;
    assert_ne!(first, other_account, "account が違えば別の profile になる");
}
