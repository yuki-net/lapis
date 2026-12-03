use super::support::*;

#[test]
fn oidc_device_requires_approval_and_revocation_blocks_reconnect() {
    let mut auth = setup();
    auth.enable();
    auth.enable_oidc(
        std::sync::Arc::new(crate::oidc::test_verifier()),
        OidcClientConfig {
            issuer: "https://idp.example".to_owned(),
            client_id: "snowfairy".to_owned(),
            scopes: vec!["openid".to_owned()],
        },
    );
    let hello = hello("web-1");
    let (_, workspace) = ids();
    let token = crate::oidc::test_token("alice", jsonwebtoken::get_current_timestamp() + 300);

    assert!(matches!(
        auth.authenticate_oidc(&token, &hello, &workspace, &CapabilitySet::default()),
        Err(AuthError::DeviceApprovalRequired)
    ));
    let device = auth
        .devices()
        .into_iter()
        .find(|device| device.client_id == "web-1")
        .unwrap();
    assert_eq!(device.status, DeviceStatus::Pending);

    assert!(auth.approve_device(&device.id));
    assert!(
        auth.authenticate_oidc(&token, &hello, &workspace, &CapabilitySet::default())
            .is_ok()
    );

    assert!(auth.revoke_device(&device.id));
    assert!(matches!(
        auth.authenticate_oidc(&token, &hello, &workspace, &CapabilitySet::default()),
        Err(AuthError::DeviceRevoked)
    ));
    assert!(!auth.approve_device("missing"));
    assert!(!auth.revoke_device("missing"));
}

#[test]
fn token_authentication_registers_an_approved_device() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth
        .complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();

    auth.authenticate(&credential, &client, &workspace).unwrap();

    let device = auth
        .devices()
        .into_iter()
        .find(|device| device.client_id == client.as_str())
        .unwrap();
    assert_eq!(device.status, DeviceStatus::Approved);
    assert!(device.approved_at.is_some());
}

#[test]
fn revoking_a_token_device_invalidates_active_sessions_and_reconnect() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth
        .complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();
    let session = auth.authenticate(&credential, &client, &workspace).unwrap();
    let device = auth
        .devices()
        .into_iter()
        .find(|device| device.client_id == client.as_str())
        .unwrap();

    assert!(auth.require_active_session(&session).is_ok());
    assert!(auth.revoke_device(&device.id));
    assert!(matches!(
        auth.require_active_session(&session),
        Err(AuthError::CredentialUnavailable)
    ));
    assert!(matches!(
        auth.authenticate(&credential, &client, &workspace),
        Err(AuthError::CredentialUnavailable)
    ));
}

#[test]
fn pairing_for_another_workspace_is_rejected_without_keeping_a_credential() {
    let mut auth = setup();
    let (_, workspace) = ids();
    let other = WorkspaceId::try_new("workspace-2").unwrap();
    auth.enable();
    let request = hello("mismatched-web");
    let token = auth.begin_pairing(workspace).unwrap();
    let before = auth.export_credentials().len();
    assert!(matches!(
        auth.complete_pairing_and_authenticate(
            &token,
            &request,
            Some(&other),
            &CapabilitySet::default()
        ),
        Err(AuthError::WorkspaceMismatch)
    ));
    assert_eq!(auth.export_credentials().len(), before);
}

#[test]
fn rejected_pairing_does_not_leave_a_credential_for_a_revoked_device() {
    let mut auth = setup();
    let (_, workspace) = ids();
    auth.set_workspace_resolver(Arc::new(TestResolver::new(
        workspace.clone(),
        vec![workspace.clone()],
    )));
    auth.enable();
    let request = hello("revoked-web");
    let token = auth.begin_user_session_pairing(workspace.clone()).unwrap();
    auth.complete_pairing_and_authenticate(&token, &request, None, &CapabilitySet::default())
        .unwrap();
    let device = auth
        .devices()
        .into_iter()
        .find(|device| device.client_id == "revoked-web")
        .unwrap();
    assert!(auth.revoke_device(&device.id));
    let before = auth.export_credentials().len();
    let token = auth.begin_user_session_pairing(workspace).unwrap();
    assert!(matches!(
        auth.complete_pairing_and_authenticate(&token, &request, None, &CapabilitySet::default()),
        Err(AuthError::DeviceRevoked)
    ));
    assert_eq!(auth.export_credentials().len(), before);
}

#[test]
fn pairing_persists_before_returning_credential_and_failure_disables_auth() {
    struct Store {
        saved: std::sync::Mutex<Option<(Vec<StoredCredential>, Vec<StoredDevice>)>>,
        fail: bool,
    }
    impl AuthPersistence for Store {
        fn save(
            &self,
            credentials: &[StoredCredential],
            devices: &[StoredDevice],
        ) -> Result<(), AuthPersistenceError> {
            if self.fail {
                return Err(AuthPersistenceError);
            }
            *self.saved.lock().unwrap() = Some((credentials.to_vec(), devices.to_vec()));
            Ok(())
        }
    }
    let (_, workspace) = ids();
    let mut auth = setup();
    auth.set_workspace_resolver(Arc::new(TestResolver::new(
        workspace.clone(),
        vec![workspace.clone()],
    )));
    auth.enable();
    let store = Arc::new(Store {
        saved: std::sync::Mutex::new(None),
        fail: false,
    });
    auth.set_persistence(store.clone());
    let token = auth.begin_user_session_pairing(workspace.clone()).unwrap();
    let request = hello("persisted-web");
    let (credential, _) = auth
        .complete_pairing_and_authenticate(&token, &request, None, &CapabilitySet::default())
        .unwrap();
    let (credentials, devices) = store.saved.lock().unwrap().clone().unwrap();
    assert!(
        credentials
            .iter()
            .any(|item| item.id == credential.id().as_str())
    );
    assert!(devices.iter().any(|item| item.client_id == "persisted-web"));

    let mut restored = setup();
    restored.set_workspace_resolver(Arc::new(TestResolver::new(
        workspace.clone(),
        vec![workspace.clone()],
    )));
    restored.import_credentials(credentials);
    restored.import_devices(devices);
    restored.enable();
    assert!(
        restored
            .authenticate_auto(&credential, &request.client_id)
            .is_ok()
    );

    restored.set_persistence(store.clone());
    let device_id = restored
        .devices()
        .into_iter()
        .find(|device| device.client_id == "persisted-web")
        .unwrap()
        .id;
    assert!(restored.revoke_device_and_persist(&device_id).unwrap());
    let (credentials, devices) = store.saved.lock().unwrap().clone().unwrap();
    let mut after_revocation = setup();
    after_revocation.set_workspace_resolver(Arc::new(TestResolver::new(
        workspace.clone(),
        vec![workspace.clone()],
    )));
    after_revocation.import_credentials(credentials);
    after_revocation.import_devices(devices);
    after_revocation.enable();
    assert!(
        after_revocation
            .authenticate_auto(&credential, &request.client_id)
            .is_err()
    );

    restored.set_persistence(Arc::new(Store {
        saved: std::sync::Mutex::new(None),
        fail: true,
    }));
    let second = restored.begin_user_session_pairing(workspace).unwrap();
    assert!(matches!(
        restored.complete_pairing_and_authenticate(
            &second,
            &hello("other-web"),
            None,
            &CapabilitySet::default()
        ),
        Err(AuthError::PersistenceUnavailable)
    ));
    assert!(!restored.is_enabled());
}

#[test]
fn devices_survive_restart_and_pending_remains_pending() {
    let mut auth = setup();
    auth.enable();
    auth.enable_oidc(
        std::sync::Arc::new(crate::oidc::test_verifier()),
        OidcClientConfig {
            issuer: "https://idp.example".to_owned(),
            client_id: "snowfairy".to_owned(),
            scopes: vec!["openid".to_owned()],
        },
    );
    let hello = hello("web-2");
    let (_, workspace) = ids();
    let token = crate::oidc::test_token("alice", jsonwebtoken::get_current_timestamp() + 300);
    assert!(
        auth.authenticate_oidc(&token, &hello, &workspace, &CapabilitySet::default())
            .is_err()
    );

    let exported = auth.export_devices();
    let mut restarted = setup();
    restarted.enable();
    restarted.import_devices(exported);

    let device = restarted
        .devices()
        .into_iter()
        .find(|device| device.client_id == "web-2")
        .unwrap();
    assert_eq!(device.status, DeviceStatus::Pending);
}

/// Web 招待（user scope）は ClientKind::Web でも host.* を一切与えない。
/// 招待経由の web client が host.manage を要求しても User scope に制限される。
#[test]
fn web_invitation_never_grants_host_capabilities() {
    let mut auth = setup();
    let manage = CapabilityId::try_new(capability::HOST_MANAGE).unwrap();
    let invite = CapabilityId::try_new("host.invite").unwrap();
    let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
    let files = CapabilityId::try_new(capability::FILES_READ).unwrap();
    let requested =
        CapabilitySet::try_new([manage, invite, switch.clone(), files.clone()]).unwrap();
    auth.policy = AuthPolicy::new(requested.clone());
    auth.enable();
    let (client, workspace) = ids();
    let mut web_hello = hello("greedy-web");
    web_hello.client_kind = ClientKind::Web;
    web_hello.requested_capabilities = requested.clone();

    // HostInvite が発行するのと同じ user scope の token で配る。
    let token = auth.begin_user_session_pairing(workspace.clone()).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();
    let grant = auth.authenticate(&credential, &client, &workspace).unwrap();
    assert!(
        grant
            .capabilities()
            .iter()
            .all(|capability| !capability.as_str().starts_with("host.")),
        "web invitation must not grant host.* capabilities"
    );
    assert!(grant.capabilities().contains(&switch));
    assert!(grant.capabilities().contains(&files));
    // host.* を持たないので host.invite 要求は認可されない。
    assert!(matches!(
        auth.authorize_request(
            &grant,
            &RequestBody::HostInvite(protocol_wire::HostInviteRequest {})
        ),
        Err(AccessError::Authorization(_))
    ));
}
