use super::support::*;

#[test]
fn hello_advertises_oidc_when_enabled() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut session = ConnectionSession::new();
        let reply = session
            .receive(
                ClientMessage::Hello(hello()),
                &oidc_auth(),
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let ServerMessage::AuthRequired(required) = reply.message else {
            panic!("expected auth required");
        };
        assert_eq!(required.methods, vec![AuthMethod::Token, AuthMethod::Oidc]);
        assert_eq!(required.oidc, Some(oidc_client()));
    });
}

#[test]
fn oidc_authentication_creates_session() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let auth = oidc_auth();
        let token = crate::oidc::test_token("alice", jsonwebtoken::get_current_timestamp() + 300);
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let mut session = ConnectionSession::new();
        session
            .receive(
                ClientMessage::Hello(hello()),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let reply = session
            .receive(
                ClientMessage::Oidc(OidcRequest::new(hello(), workspace, token)),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(reply.message, ServerMessage::Authenticated(_)));
        assert!(session.is_authenticated());
    });
}

#[test]
fn authenticate_without_workspace_uses_credential_workspace() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let auth = auth();
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let token = auth
            .lock()
            .unwrap()
            .begin_pairing(workspace.clone())
            .unwrap();
        let mut session = ConnectionSession::new();
        let paired = session
            .receive(
                ClientMessage::Pair(PairRequest::new(hello(), token.secret_bytes())),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let mut paired = match paired.message {
            ServerMessage::Paired(response) => response,
            _ => panic!("expected paired response"),
        };
        let credential_id = paired.credential_id().unwrap();
        let secret = paired.take_secret().unwrap();
        session.disconnect(&auth, &ListHandler);

        let mut reconnected = ConnectionSession::new();
        let reply = reconnected
            .receive(
                ClientMessage::Authenticate(AuthenticateRequest::new_auto(
                    hello(),
                    &credential_id,
                    &secret,
                )),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let ServerMessage::Authenticated(hello) = reply.message else {
            panic!("expected authenticated response");
        };
        assert_eq!(hello.workspace_id, Some(workspace));
        reconnected.disconnect(&auth, &ListHandler);
    });
}

#[test]
fn oidc_without_workspace_uses_handler_default_workspace() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let auth = oidc_auth();
        let token = crate::oidc::test_token("alice", jsonwebtoken::get_current_timestamp() + 300);
        let mut session = ConnectionSession::new();
        let reply = session
            .receive(
                ClientMessage::Oidc(OidcRequest::new_auto(hello(), token)),
                &auth,
                &DefaultWorkspaceHandler,
                Duration::from_secs(1),
            )
            .await;
        let ServerMessage::Authenticated(hello) = reply.message else {
            panic!("expected authenticated response");
        };
        assert_eq!(
            hello.workspace_id,
            Some(WorkspaceId::try_new("workspace-1").unwrap())
        );
    });
}

#[test]
fn expired_oidc_token_is_rejected() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let auth = oidc_auth();
        let token = crate::oidc::test_token("alice", jsonwebtoken::get_current_timestamp() - 120);
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let mut session = ConnectionSession::new();
        session
            .receive(
                ClientMessage::Hello(hello()),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let reply = session
            .receive(
                ClientMessage::Oidc(OidcRequest::new(hello(), workspace, token)),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(reply.message, ServerMessage::Error(_)));
        assert!(reply.close);
        assert!(!session.is_authenticated());
    });
}
