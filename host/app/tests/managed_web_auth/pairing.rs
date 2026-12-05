use host_remote::*;
use protocol_wire::*;
use sha2::Digest;

use super::support::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn managed_host_persists_web_pairing_and_revocation_across_crashes() {
    let root = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let host = ManagedHost::start(root.path(), state.path());
    let mut owner = host.owner().await;
    let ResponseBody::HostInvite(invite) = request(
        &mut owner,
        "invite",
        RequestBody::HostInvite(HostInviteRequest {}),
    )
    .await
    else {
        panic!("invite")
    };
    // 案内先の候補は実際に待ち受けたアドレスで、証明書の指紋は提示した DER と一致する。
    let ResponseBody::HostAddressList(addresses) = request(
        &mut owner,
        "addresses",
        RequestBody::HostAddressList(HostAddressListRequest {}),
    )
    .await
    else {
        panic!("addresses")
    };
    assert_eq!(addresses.addresses.len(), 1);
    assert_eq!(
        addresses.addresses[0]
            .parse::<std::net::SocketAddr>()
            .unwrap(),
        host.web_address()
    );
    assert_eq!(
        invite.certificate_sha256,
        format!("{:x}", sha2::Sha256::digest(host.certificate()))
    );
    assert_eq!(invite.server_name, "snowfairy-host");
    assert!(!invite.host_name.trim().is_empty());
    assert!(invite.expires_at > 0);
    let mut token = zeroize::Zeroizing::new([0u8; 32]);
    for (i, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&invite.token[i * 2..i * 2 + 2], 16).unwrap();
    }
    let mut web = host.connect().await;
    web.send(&ClientMessage::Auth(AuthRequest::pairing_token(
        hello("web-restart-test"),
        None,
        &token,
    )))
    .await
    .unwrap();
    let ServerMessage::Accepted(mut paired) = receive(&mut web).await else {
        panic!("pair")
    };
    let mut issued = paired
        .credential
        .take()
        .expect("pairing issues a credential");
    let credential = issued.credential_id().unwrap();
    let secret = zeroize::Zeroizing::new(issued.take_secret().unwrap());
    drop(web);
    drop(owner);
    drop(host);

    let host = ManagedHost::start(root.path(), state.path());
    let mut web = host.connect().await;
    web.send(&ClientMessage::Auth(AuthRequest::device_token(
        hello("web-restart-test"),
        None,
        &credential,
        &secret,
    )))
    .await
    .unwrap();
    assert!(matches!(
        receive(&mut web).await,
        ServerMessage::Accepted(_)
    ));
    let mut owner = host.owner().await;
    let ResponseBody::HostDeviceList(list) = request(
        &mut owner,
        "devices",
        RequestBody::HostDeviceList(HostDeviceListRequest {}),
    )
    .await
    else {
        panic!("devices")
    };
    let device = list
        .devices
        .iter()
        .find(|device| device.client_id == "web-restart-test")
        .unwrap();
    assert!(matches!(
        request(
            &mut owner,
            "revoke",
            RequestBody::HostDeviceRevoke(HostDeviceRevokeRequest {
                device_id: device.id.clone()
            })
        )
        .await,
        ResponseBody::HostDeviceRevoke(HostDeviceRevokeResponse { revoked: true })
    ));
    drop(web);
    drop(owner);
    drop(host);

    let host = ManagedHost::start(root.path(), state.path());
    let mut web = host.connect().await;
    web.send(&ClientMessage::Auth(AuthRequest::device_token(
        hello("web-restart-test"),
        None,
        &credential,
        &secret,
    )))
    .await
    .unwrap();
    assert!(matches!(receive(&mut web).await, ServerMessage::Error(_)));
    let mut owner = host.owner().await;
    let ResponseBody::HostInvite(invite) = request(
        &mut owner,
        "reinvite",
        RequestBody::HostInvite(HostInviteRequest {}),
    )
    .await
    else {
        panic!("reinvite")
    };
    let mut token = zeroize::Zeroizing::new([0u8; 32]);
    for (i, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&invite.token[i * 2..i * 2 + 2], 16).unwrap();
    }
    let mut replacement = host.connect().await;
    replacement
        .send(&ClientMessage::Auth(AuthRequest::pairing_token(
            hello("web-new-device"),
            None,
            &token,
        )))
        .await
        .unwrap();
    assert!(matches!(
        receive(&mut replacement).await,
        ServerMessage::Accepted(_)
    ));
}
