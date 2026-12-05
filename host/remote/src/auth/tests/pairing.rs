use super::support::*;

#[test]
fn disabled_by_default_and_disable_preserves_paired_credentials() {
    let mut auth = setup();
    let (client, workspace) = ids();
    let requested = CapabilitySet::default();
    assert!(matches!(
        auth.begin_pairing(workspace.clone()),
        Err(AuthError::Disabled)
    ));

    auth.enable();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();
    let old_grant = auth.authenticate(&credential, &client, &workspace).unwrap();
    auth.disable();

    assert!(!auth.is_enabled());
    assert!(matches!(
        auth.authenticate(&credential, &client, &workspace),
        Err(AuthError::Disabled)
    ));
    auth.enable();
    assert!(matches!(
        auth.require_active_session(&old_grant),
        Err(AuthError::CredentialUnavailable)
    ));
    assert!(auth.authenticate(&credential, &client, &workspace).is_ok());
}

#[test]
fn pairing_is_one_time_and_credential_is_bound() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let requested = CapabilitySet::default();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();
    assert!(matches!(
        auth.complete_pairing(&token, &client, &requested),
        Err(AuthError::PairingUnavailable)
    ));
    let other_client = ClientId::try_new("client-2").unwrap();
    assert!(matches!(
        auth.authenticate(&credential, &other_client, &workspace),
        Err(AuthError::CredentialBindingMismatch)
    ));
}

#[test]
fn expired_pairing_and_credential_are_rejected() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let requested = CapabilitySet::default();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    auth.clock.0 = 110;
    assert!(matches!(
        auth.complete_pairing(&token, &client, &requested),
        Err(AuthError::PairingUnavailable)
    ));

    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();
    auth.clock.0 = 130;
    assert!(matches!(
        auth.authenticate(&credential, &client, &workspace),
        Err(AuthError::CredentialExpired)
    ));
}

#[test]
fn exported_credentials_survive_a_restart_and_expired_ones_are_dropped() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth
        .complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();
    let exported = auth.export_credentials();
    assert_eq!(exported.len(), 1);

    let mut restarted = setup();
    restarted.enable();
    restarted.import_credentials(exported);
    assert!(
        restarted
            .authenticate(&credential, &client, &workspace)
            .is_ok()
    );

    let mut expired = setup();
    expired.clock.0 = 130;
    expired.import_credentials(restarted.export_credentials());
    assert!(expired.export_credentials().is_empty());
}

#[test]
fn only_host_owner_can_authenticate_for_another_workspace() {
    let mut auth = setup();
    let owner = CapabilityId::try_new(capability::HOST_MANAGE).unwrap();
    let capabilities = CapabilitySet::try_new([
        owner,
        CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap(),
    ])
    .unwrap();
    auth.policy = AuthPolicy::new(capabilities.clone());
    auth.enable();
    let (client, workspace) = ids();
    let other = WorkspaceId::try_new("workspace-2").unwrap();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let guest = auth
        .complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();
    assert!(matches!(
        auth.authenticate(&guest, &client, &other),
        Err(AuthError::WorkspaceMismatch)
    ));
    let token = auth.begin_owner_pairing(workspace).unwrap();
    let credential = auth
        .complete_pairing(&token, &client, &capabilities)
        .unwrap();
    let grant = auth.authenticate(&credential, &client, &other).unwrap();
    assert_eq!(grant.workspace_id(), &other);
    assert!(matches!(
        auth.authenticate(
            &credential,
            &ClientId::try_new("another-client").unwrap(),
            &other
        ),
        Err(AuthError::CredentialBindingMismatch)
    ));
    // 所有者も一つのsessionから別Workspaceの通常操作はできない。
    assert!(matches!(
        auth.authorize_request(
            &grant,
            &RequestBody::WorkspaceConnect(protocol_wire::WorkspaceConnectRequest {
                workspace_id: ids().1
            })
        ),
        Err(AccessError::Authorization(
            crate::AuthorizationError::WorkspaceDenied
        ))
    ));
    assert!(auth.revoke(credential.id()));
    assert!(auth.require_active_session(&grant).is_err());
}

#[test]
fn user_session_pairing_allows_switch_without_host_management() {
    let mut auth = setup();
    let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
    let register = CapabilityId::try_new(capability::WORKSPACES_REGISTER).unwrap();
    let manage = CapabilityId::try_new(capability::HOST_MANAGE).unwrap();
    let future_host_capability = CapabilityId::try_new("host.future-admin").unwrap();
    let list = CapabilityId::try_new(capability::WORKSPACES).unwrap();
    let requested = CapabilitySet::try_new([
        switch.clone(),
        register.clone(),
        manage.clone(),
        future_host_capability.clone(),
        list,
    ])
    .unwrap();
    auth.policy = AuthPolicy::new(requested.clone());
    auth.enable();
    let (client, workspace) = ids();
    let other = WorkspaceId::try_new("workspace-2").unwrap();
    let normal = auth.begin_pairing(workspace.clone()).unwrap();
    let normal = auth.complete_pairing(&normal, &client, &requested).unwrap();
    let normal_grant = auth.authenticate(&normal, &client, &workspace).unwrap();
    assert!(!normal_grant.capabilities().contains(&switch));
    assert!(!normal_grant.capabilities().contains(&register));
    assert!(!normal_grant.capabilities().contains(&manage));
    assert!(
        !normal_grant
            .capabilities()
            .contains(&future_host_capability)
    );
    assert!(matches!(
        auth.authenticate(&normal, &client, &other),
        Err(AuthError::WorkspaceMismatch)
    ));
    let user = auth.begin_user_session_pairing(workspace.clone()).unwrap();
    let user = auth.complete_pairing(&user, &client, &requested).unwrap();
    let grant = auth.authenticate(&user, &client, &other).unwrap();
    assert!(grant.capabilities().contains(&switch));
    assert!(grant.capabilities().contains(&register));
    assert!(!grant.capabilities().contains(&manage));
    assert!(!grant.capabilities().contains(&future_host_capability));
    assert!(matches!(
        grant.require_workspace(&workspace),
        Err(AuthorizationError::WorkspaceDenied)
    ));
    assert!(auth.revoke(user.id()));
    assert!(auth.require_active_session(&grant).is_err());
}

#[test]
fn issued_pairing_reports_its_expiry_until_it_is_used() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_pairing(workspace).unwrap();
    // pairing の期限は照合と同じ時計から取る（TestClock 100 + lifetime 10）。
    assert_eq!(auth.pairing_expires_at(&token), Some(110));
    auth.complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();
    assert_eq!(auth.pairing_expires_at(&token), None);
}
