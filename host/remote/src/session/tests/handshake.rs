use super::support::*;

#[test]
fn request_before_authentication_is_rejected_and_closed() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut session = ConnectionSession::new();
        let reply = session
            .receive(
                ClientMessage::Request(list_request()),
                &auth(),
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;

        assert!(reply.close);
        assert!(matches!(reply.message, ServerMessage::Error(_)));
    });
}

#[test]
fn hello_requests_supported_authentication_methods() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut session = ConnectionSession::new();
        let reply = session
            .receive(
                ClientMessage::Hello(hello()),
                &auth(),
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;

        assert!(!reply.close);
        let ServerMessage::AuthRequired(required) = reply.message else {
            panic!("expected auth.required");
        };
        assert_eq!(
            required.methods,
            vec![
                protocol_wire::AuthMethod::PairingToken,
                protocol_wire::AuthMethod::DeviceToken
            ]
        );
    });
}

#[test]
fn hello_then_pair_authenticates() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let auth = auth();
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let token = auth.lock().unwrap().begin_pairing(workspace).unwrap();
        let mut session = ConnectionSession::new();
        session
            .receive(
                ClientMessage::Hello(hello()),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let paired = session
            .receive(
                ClientMessage::Auth(AuthRequest::pairing_token(
                    hello(),
                    None,
                    token.secret_bytes(),
                )),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;

        assert!(matches!(paired.message, ServerMessage::Accepted(_)));
    });
}

#[test]
fn pairing_authenticates_then_dispatches_authorized_requests() {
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
                ClientMessage::Auth(AuthRequest::pairing_token(
                    hello(),
                    None,
                    token.secret_bytes(),
                )),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;

        assert!(!paired.close);
        assert!(session.is_authenticated());
        let paired_json = serde_json::to_string(&paired.message).unwrap();
        assert!(matches!(paired.message, ServerMessage::Accepted(_)));

        let response = session
            .receive(
                ClientMessage::Request(list_request()),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(!response.close);
        assert!(matches!(
            response.message,
            ServerMessage::Response(ResponseEnvelope {
                body: ResponseBody::WorkspaceList(_),
                ..
            })
        ));
        let duplicate = session
            .receive(
                ClientMessage::Request(list_request()),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(
            duplicate.message,
            ServerMessage::Response(ResponseEnvelope {
                body: ResponseBody::Error(ref error),
                ..
            }) if error.code.as_str() == INVALID_REQUEST
        ));
        session.disconnect(&auth, &ListHandler);

        let mut paired = match serde_json::from_str::<ServerMessage>(&paired_json).unwrap() {
            ServerMessage::Accepted(response) => response,
            _ => panic!("expected paired response"),
        };
        let mut issued = paired.credential.take().unwrap();
        let credential_id = issued.credential_id().unwrap();
        let secret = issued.take_secret().unwrap();
        let mut reconnected = ConnectionSession::new();
        let authenticated = reconnected
            .receive(
                ClientMessage::Auth(AuthRequest::device_token(
                    hello(),
                    Some(workspace),
                    &credential_id,
                    &secret,
                )),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(!authenticated.close);
        assert!(matches!(authenticated.message, ServerMessage::Accepted(_)));
        reconnected.disconnect(&auth, &ListHandler);
    });
}

#[test]
fn timed_out_workspace_switch_closes_the_session() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
        let connect = CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap();
        let config = AuthConfig::new(
            PairingLifetime::new(Duration::from_secs(30).as_secs()).unwrap(),
            CredentialLifetime::new(Duration::from_secs(300).as_secs()).unwrap(),
        );
        let capabilities = CapabilitySet::try_new([switch, connect]).unwrap();
        let mut auth = RemoteAuth::system(config, AuthPolicy::new(capabilities.clone()));
        auth.enable();
        let auth = Arc::new(Mutex::new(auth));
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let mut identity = hello();
        identity.requested_capabilities = capabilities;
        let token = auth
            .lock()
            .unwrap()
            .begin_user_session_pairing(workspace)
            .unwrap();
        let mut session = ConnectionSession::new();
        session
            .receive(
                ClientMessage::Auth(AuthRequest::pairing_token(
                    identity,
                    None,
                    token.secret_bytes(),
                )),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;

        let reply = session
            .receive(
                ClientMessage::Request(RequestEnvelope {
                    request_id: RequestId::try_new("switch").unwrap(),
                    body: RequestBody::WorkspaceConnect(protocol_wire::WorkspaceConnectRequest {
                        workspace_id: WorkspaceId::try_new("workspace-2").unwrap(),
                    }),
                }),
                &auth,
                &PendingHandler,
                Duration::from_millis(1),
            )
            .await;
        // 切替の適用有無を判別できないため、grant を古いまま使い続けず接続を閉じる。
        assert!(reply.close);
        session.disconnect(&auth, &PendingHandler);
    });
}

#[test]
fn backend_request_timeout_returns_retryable_error() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let auth = auth();
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let token = auth.lock().unwrap().begin_pairing(workspace).unwrap();
        let mut session = ConnectionSession::new();
        session
            .receive(
                ClientMessage::Auth(AuthRequest::pairing_token(
                    hello(),
                    None,
                    token.secret_bytes(),
                )),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;

        let reply = session
            .receive(
                ClientMessage::Request(list_request()),
                &auth,
                &PendingHandler,
                Duration::from_millis(1),
            )
            .await;
        let ServerMessage::Response(ResponseEnvelope {
            body: ResponseBody::Error(error),
            ..
        }) = reply.message
        else {
            panic!("expected timeout error response");
        };
        assert_eq!(error.code.as_str(), INTERNAL);
        assert!(error.retryable);
        assert!(!reply.close);
        session.disconnect(&auth, &PendingHandler);
    });
}
