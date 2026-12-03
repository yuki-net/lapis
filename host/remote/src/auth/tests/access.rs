use super::support::*;

#[test]
fn workspace_switch_needs_both_the_capability_and_a_closed_attachment() {
    let mut auth = setup();
    let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
    let connect = CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap();
    let requested = CapabilitySet::try_new([switch.clone(), connect]).unwrap();
    auth.policy = AuthPolicy::new(requested.clone());
    auth.enable();
    let (client, workspace) = ids();
    let other = WorkspaceId::try_new("workspace-2").unwrap();

    // 切替権限が無い Session は、別 Workspace への connect を認可されない。
    let normal = auth.begin_pairing(workspace.clone()).unwrap();
    let normal = auth.complete_pairing(&normal, &client, &requested).unwrap();
    let normal = auth.authenticate(&normal, &client, &workspace).unwrap();
    assert!(matches!(
        auth.authorize_request(
            &normal,
            &RequestBody::WorkspaceConnect(protocol_wire::WorkspaceConnectRequest {
                workspace_id: other.clone(),
            })
        ),
        Err(AccessError::Authorization(
            AuthorizationError::WorkspaceDenied
        ))
    ));

    // 切替権限があれば、connect 自体は別 Workspace でも認可される。
    let user = auth.begin_user_session_pairing(workspace.clone()).unwrap();
    let user = auth.complete_pairing(&user, &client, &requested).unwrap();
    let grant = auth.authenticate(&user, &client, &workspace).unwrap();
    let switching = RequestBody::WorkspaceConnect(protocol_wire::WorkspaceConnectRequest {
        workspace_id: other.clone(),
    });
    assert!(auth.authorize_request(&grant, &switching).is_ok());

    // 切替権限があっても、connect 以外は接続中の Workspace に限定したまま。
    assert!(matches!(
        auth.authorize_request(
            &grant,
            &RequestBody::FileTree(protocol_wire::FileTreeRequest {
                workspace_id: other.clone(),
                path: None,
            })
        ),
        Err(AccessError::Authorization(
            AuthorizationError::WorkspaceDenied
        ))
    ));
}

#[test]
fn user_session_authenticate_auto_resolves_the_primary_workspace() {
    let mut auth = setup();
    let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
    let requested = CapabilitySet::try_new([switch.clone()]).unwrap();
    auth.policy = AuthPolicy::new(requested.clone());
    auth.enable();
    let (client, workspace) = ids();
    let primary = WorkspaceId::try_new("workspace-2").unwrap();
    auth.set_workspace_resolver(Arc::new(TestResolver::new(
        primary.clone(),
        vec![workspace.clone(), primary.clone()],
    )));
    let token = auth.begin_user_session_pairing(workspace).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();

    // 切り替え可能な credential は Workspace に固定しない。
    assert_eq!(auth.export_credentials()[0].workspace_id, None);
    let grant = auth.authenticate_auto(&credential, &client).unwrap();
    assert_eq!(grant.workspace_id(), &primary);

    let unknown = WorkspaceId::try_new("workspace-unknown").unwrap();
    assert!(matches!(
        auth.authenticate(&credential, &client, &unknown),
        Err(AuthError::WorkspaceUnavailable)
    ));
    assert_eq!(
        auth.authenticate_auto_with_host(&credential, &client, Some("host-1"))
            .unwrap()
            .workspace_id(),
        &primary
    );
    assert!(matches!(
        auth.authenticate_auto_with_host(&credential, &client, Some("other-host")),
        Err(AuthError::HostMismatch)
    ));
}

#[test]
fn auto_authentication_without_primary_workspace_is_unavailable() {
    let mut auth = setup();
    let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
    let requested = CapabilitySet::try_new([switch]).unwrap();
    auth.policy = AuthPolicy::new(requested.clone());
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_user_session_pairing(workspace).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();

    assert!(matches!(
        auth.authenticate_auto(&credential, &client),
        Err(AuthError::WorkspaceUnavailable)
    ));
}

#[test]
fn requested_capabilities_are_intersected_with_backend_policy() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let requested = CapabilitySet::try_new([
        CapabilityId::try_new(capability::FILES_READ).unwrap(),
        CapabilityId::try_new(capability::EXTENSIONS_EXECUTE).unwrap(),
    ])
    .unwrap();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();
    let grant = auth.authenticate(&credential, &client, &workspace).unwrap();
    let files = CapabilityId::try_new(capability::FILES_READ).unwrap();
    let extension = CapabilityId::try_new(capability::EXTENSIONS_EXECUTE).unwrap();
    assert_eq!(grant.require_capability(&files), Ok(()));
    assert!(matches!(
        grant.require_capability(&extension),
        Err(crate::AuthorizationError::CapabilityDenied(_))
    ));
    let files_request = RequestBody::FileTree(protocol_wire::FileTreeRequest {
        workspace_id: workspace.clone(),
        path: None,
    });
    let extension_request =
        RequestBody::HostExtensionDispatch(protocol_wire::HostExtensionDispatchRequest {
            id: "test.extension".into(),
            operation: "test.v1.run".into(),
            payload: "{}".into(),
        });
    assert!(auth.authorize_request(&grant, &files_request).is_ok());
    assert!(matches!(
        auth.authorize_request(&grant, &extension_request),
        Err(AccessError::Authorization(_))
    ));
    let other_workspace_request = RequestBody::FileTree(protocol_wire::FileTreeRequest {
        workspace_id: WorkspaceId::try_new("workspace-2").unwrap(),
        path: None,
    });
    assert!(matches!(
        auth.authorize_request(&grant, &other_workspace_request),
        Err(AccessError::Authorization(
            crate::AuthorizationError::WorkspaceDenied
        ))
    ));
}

#[test]
fn credential_rejects_wrong_secret_and_revocation() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let requested = CapabilitySet::default();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth.complete_pairing(&token, &client, &requested).unwrap();
    let grant = auth.authenticate(&credential, &client, &workspace).unwrap();
    let mut wrong = [0; SECRET_BYTES];
    wrong[0] = 255;
    let forged = CredentialHandle::new(credential.id().clone(), wrong);
    assert!(matches!(
        auth.authenticate(&forged, &client, &workspace),
        Err(AuthError::CredentialUnavailable)
    ));
    assert!(auth.revoke(credential.id()));
    assert!(!auth.revoke(credential.id()));
    assert!(matches!(
        auth.authenticate(&credential, &client, &workspace),
        Err(AuthError::CredentialUnavailable)
    ));
    assert!(matches!(
        auth.require_active_session(&grant),
        Err(AuthError::CredentialUnavailable)
    ));
}

#[test]
fn secret_debug_output_is_redacted() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth
        .complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();
    assert_eq!(format!("{token:?}"), "PairingToken(REDACTED)");
    assert!(!format!("{credential:?}").contains("010203"));
    assert!(format!("{credential:?}").contains("REDACTED"));
}

#[test]
fn every_authentication_creates_a_fresh_session_id() {
    let mut auth = setup();
    auth.enable();
    let (client, workspace) = ids();
    let token = auth.begin_pairing(workspace.clone()).unwrap();
    let credential = auth
        .complete_pairing(&token, &client, &CapabilitySet::default())
        .unwrap();

    let first = auth.authenticate(&credential, &client, &workspace).unwrap();
    let second = auth.authenticate(&credential, &client, &workspace).unwrap();
    assert_ne!(first.session_id(), second.session_id());
}

#[test]
fn pending_pairings_are_bounded() {
    let mut auth = setup();
    auth.enable();
    let (_, workspace) = ids();
    for _ in 0..MAX_PENDING_PAIRINGS {
        auth.begin_pairing(workspace.clone()).unwrap();
    }
    assert!(matches!(
        auth.begin_pairing(workspace),
        Err(AuthError::CapacityReached)
    ));
}
