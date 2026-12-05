//! HostRemoteHandler の認可・端末管理・招待を QUIC 無しで検証する。
//!
//! handler を直接駆動する。server も証明書も tokio の multi thread runtime も不要。
//! 拡張ゲートの検証は `tests/remote_extensions.rs` が持つ。

mod common;

use common::{Scope, env, forbidden, grant, handle, hello, owner_capabilities, runtime};
use protocol_wire::*;

/// Workspace 限定の client は host 管理操作を一切使えない。
#[test]
fn workspace_client_cannot_use_host_management_requests() {
    let env = env();
    let rt = runtime();
    let (_credential, grant) = grant(
        &env,
        Scope::Workspace,
        "guest",
        &host_app::supported_capabilities(),
    );
    let requests = [
        (1, RequestBody::HostInvite(HostInviteRequest {})),
        (2, RequestBody::HostDeviceList(HostDeviceListRequest {})),
        (
            3,
            RequestBody::HostDeviceRevoke(HostDeviceRevokeRequest {
                device_id: "device-x".into(),
            }),
        ),
        (
            4,
            RequestBody::HostWorktree(protocol_types::editor_core::TaskId::new("unknown")),
        ),
        (
            5,
            RequestBody::DocumentRelocate(DocumentRelocateRequest {
                document_id: DocumentId::try_new("unknown").unwrap(),
                destination_workspace: env.workspace.clone(),
                base_revision: Revision::new(1),
                path: WorkspaceRelativePath::parse("new.ts").unwrap(),
            }),
        ),
        (
            6,
            RequestBody::HostRegister(HostRegisterRequest {
                root: "/not/registered".into(),
            }),
        ),
    ];
    for (number, body) in requests {
        let method = body.method();
        assert!(
            forbidden(handle(&rt, &env, &grant, number, body)),
            "guest must not run {method}"
        );
    }
}

/// 所有者は招待を発行でき、端末一覧と失効ができる。自身の端末の失効だけは拒否され、
/// 管理 credential は失わない。
#[test]
fn owner_can_invite_and_manage_devices_but_cannot_revoke_itself() {
    let env = env();
    let rt = runtime();
    let requested = owner_capabilities();
    let (_owner_credential, owner_grant) = grant(&env, Scope::Owner, "owner", &requested);

    let ResponseBody::HostInvite(invite) = handle(
        &rt,
        &env,
        &owner_grant,
        1,
        RequestBody::HostInvite(HostInviteRequest {}),
    ) else {
        panic!("owner invitation failed")
    };
    assert_eq!(invite.token.len(), 64);
    assert!(invite.token.chars().all(|c| c.is_ascii_hexdigit()));
    // 封筒を組み立てる材料が欠けず、案内先が wildcard の bind アドレスにならない。
    assert_eq!(invite.server_name, env.invitation.server_name());
    assert_eq!(
        invite.certificate_sha256,
        env.invitation.certificate_sha256()
    );
    assert_eq!(invite.certificate_sha256.len(), 64);
    assert_eq!(invite.host_name, env.invitation.host_name());
    assert_eq!(invite.workspace_id, env.workspace.as_str());
    assert!(invite.expires_at > 0);

    let ResponseBody::HostAddressList(addresses) = handle(
        &rt,
        &env,
        &owner_grant,
        6,
        RequestBody::HostAddressList(HostAddressListRequest {}),
    ) else {
        panic!("address list failed")
    };
    let announced: Vec<std::net::SocketAddr> = addresses
        .addresses
        .iter()
        .map(|address| address.parse().expect("announced address"))
        .collect();
    assert_eq!(
        announced.as_slice(),
        env.invitation.addresses().expect("settled addresses")
    );
    assert!(
        announced
            .iter()
            .all(|address| !address.ip().is_unspecified()),
        "bind アドレスを案内しない"
    );

    let (_other_credential, _other_grant) = grant(
        &env,
        Scope::Workspace,
        "other-device",
        &host_app::supported_capabilities(),
    );

    let ResponseBody::HostDeviceList(list) = handle(
        &rt,
        &env,
        &owner_grant,
        2,
        RequestBody::HostDeviceList(HostDeviceListRequest {}),
    ) else {
        panic!("device list failed")
    };
    let own = list
        .devices
        .iter()
        .find(|device| device.client_id == "owner")
        .expect("own device is listed");
    assert!(own.is_current);
    let other = list
        .devices
        .iter()
        .find(|device| device.client_id == "other-device")
        .expect("other device is listed");
    assert!(!other.is_current);
    assert_eq!(other.kind, "desktop");

    // 自身の端末の失効は INVALID_REQUEST。その後も管理操作は使える。
    assert!(matches!(
        handle(
            &rt,
            &env,
            &owner_grant,
            3,
            RequestBody::HostDeviceRevoke(HostDeviceRevokeRequest {
                device_id: own.id.clone()
            })
        ),
        ResponseBody::Error(ref error) if error.code.as_str() == INVALID_REQUEST
    ));
    assert!(matches!(
        handle(
            &rt,
            &env,
            &owner_grant,
            4,
            RequestBody::WorkspaceList(WorkspaceListRequest::default())
        ),
        ResponseBody::WorkspaceList(_)
    ));

    // 他端末の失効は成功し、その credential は以後使えない。
    let (other_credential, _other_grant) = grant(
        &env,
        Scope::Workspace,
        "other-device-2",
        &host_app::supported_capabilities(),
    );
    let other_id = env
        .auth
        .lock()
        .unwrap()
        .devices()
        .into_iter()
        .find(|device| device.client_id == "other-device-2")
        .unwrap()
        .id;
    assert!(matches!(
        handle(
            &rt,
            &env,
            &owner_grant,
            5,
            RequestBody::HostDeviceRevoke(HostDeviceRevokeRequest {
                device_id: other_id
            })
        ),
        ResponseBody::HostDeviceRevoke(HostDeviceRevokeResponse { revoked: true })
    ));
    assert!(
        env.auth
            .lock()
            .unwrap()
            .authenticate(
                &other_credential,
                &ClientId::try_new("other-device-2").unwrap(),
                &env.workspace
            )
            .is_err(),
        "revoked device must not authenticate again"
    );
}

/// Web 招待は user scope で、host.manage を要求しても与えられない。
#[test]
fn web_invitation_grants_user_scope_without_host_management() {
    let env = env();
    let rt = runtime();
    let requested = owner_capabilities();
    let (_owner_credential, owner_grant) = grant(&env, Scope::Owner, "invite-owner", &requested);
    let ResponseBody::HostInvite(invite) = handle(
        &rt,
        &env,
        &owner_grant,
        1,
        RequestBody::HostInvite(HostInviteRequest {}),
    ) else {
        panic!("owner invitation failed")
    };
    let mut secret = [0u8; 32];
    for (index, byte) in secret.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&invite.token[index * 2..index * 2 + 2], 16).unwrap();
    }
    let token = host_remote::PairingToken::from_secret_bytes(&mut secret);

    let mut web_hello = hello("greedy-web");
    web_hello.client_kind = ClientKind::Web;
    web_hello.requested_capabilities = requested.clone();
    let (web_credential, web_grant) = {
        let mut auth = env.auth.lock().unwrap();
        let credential = auth
            .complete_pairing(&token, &web_hello.client_id, &requested)
            .unwrap();
        let grant = auth
            .authenticate(&credential, &web_hello.client_id, &env.workspace)
            .unwrap();
        (credential, grant)
    };
    assert!(
        web_grant
            .capabilities()
            .iter()
            .all(|capability| capability.as_str() != capability::HOST_MANAGE),
        "web invitation must not grant host.manage"
    );
    assert!(matches!(
        handle(
            &rt,
            &env,
            &web_grant,
            2,
            RequestBody::HostDeviceList(HostDeviceListRequest {})
        ),
        ResponseBody::Error(ref error) if error.code.as_str() == FORBIDDEN
    ));
    // 招待 token は 1 回限り。
    assert!(
        env.auth
            .lock()
            .unwrap()
            .complete_pairing(
                &token,
                &ClientId::try_new("reuse").unwrap(),
                &CapabilitySet::default()
            )
            .is_err()
    );
    let _ = web_credential;
}

/// user session は workspace 一覧・登録ができても、host の filesystem は解決できない。
#[test]
fn user_session_lists_and_registers_workspaces_without_host_management() {
    let env = env();
    let rt = runtime();
    let (_credential, grant) = grant(
        &env,
        Scope::User,
        "user-client",
        &host_app::supported_capabilities(),
    );
    let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
    let manage = CapabilityId::try_new(capability::HOST_MANAGE).unwrap();
    assert!(grant.capabilities().contains(&switch));
    assert!(!grant.capabilities().contains(&manage));

    let ResponseBody::WorkspaceList(scoped) = handle(
        &rt,
        &env,
        &grant,
        1,
        RequestBody::WorkspaceList(WorkspaceListRequest::default()),
    ) else {
        panic!("scoped list")
    };
    assert_eq!(scoped.workspaces.len(), 1);
    assert_eq!(scoped.workspaces[0].workspace_id, env.workspace);

    let extra = tempfile::tempdir().unwrap();
    assert!(matches!(
        handle(
            &rt,
            &env,
            &grant,
            2,
            RequestBody::HostRegister(HostRegisterRequest {
                root: extra.path().to_string_lossy().into_owned()
            })
        ),
        ResponseBody::HostRegister(_)
    ));
    let ResponseBody::WorkspaceList(list) = handle(
        &rt,
        &env,
        &grant,
        3,
        RequestBody::WorkspaceList(WorkspaceListRequest::default()),
    ) else {
        panic!("user list")
    };
    assert_eq!(list.workspaces.len(), 2);
    assert!(
        list.workspaces
            .iter()
            .any(|workspace| workspace.workspace_id != env.workspace)
    );
    assert!(forbidden(handle(
        &rt,
        &env,
        &grant,
        4,
        RequestBody::HostWorktree(protocol_types::editor_core::TaskId::new("untrusted"))
    )));
}
