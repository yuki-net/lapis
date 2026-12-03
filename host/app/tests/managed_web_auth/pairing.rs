use host_remote::*;
use protocol_wire::*;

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
    let mut token = zeroize::Zeroizing::new([0u8; 32]);
    for (i, byte) in token.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&invite.token[i * 2..i * 2 + 2], 16).unwrap();
    }
    let mut web = host.connect().await;
    web.send(&ClientMessage::Pair(PairRequest::new(
        hello("web-restart-test"),
        &token,
    )))
    .await
    .unwrap();
    let ServerMessage::Paired(mut paired) = receive(&mut web).await else {
        panic!("pair")
    };
    let credential = paired.credential_id().unwrap();
    let secret = zeroize::Zeroizing::new(paired.take_secret().unwrap());
    drop(web);
    drop(owner);
    drop(host);

    let host = ManagedHost::start(root.path(), state.path());
    let mut web = host.connect().await;
    web.send(&ClientMessage::Authenticate(AuthenticateRequest::new_auto(
        hello("web-restart-test"),
        &credential,
        &secret,
    )))
    .await
    .unwrap();
    assert!(matches!(
        receive(&mut web).await,
        ServerMessage::Authenticated(_)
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
    web.send(&ClientMessage::Authenticate(AuthenticateRequest::new_auto(
        hello("web-restart-test"),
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
        .send(&ClientMessage::Pair(PairRequest::new(
            hello("web-new-device"),
            &token,
        )))
        .await
        .unwrap();
    assert!(matches!(
        receive(&mut replacement).await,
        ServerMessage::Paired(_)
    ));
}
