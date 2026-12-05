use super::support::*;

/// ペアリング token は 1 回限り。使い切った token での再試行は Error + 切断。
#[test]
fn pairing_token_is_single_use() {
    runtime().block_on(async {
        let auth = auth();
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let token = auth.lock().unwrap().begin_pairing(workspace).unwrap();
        let mut first = ConnectionSession::new();
        let paired = first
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
        assert!(!paired.close);

        let mut second = ConnectionSession::new();
        let reply = second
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
        assert!(matches!(reply.message, ServerMessage::Error(_)));
        assert!(reply.close);
        assert!(!second.is_authenticated());
    });
}

/// 失効済み credential は接続中の request も再認証も拒否する。
#[test]
fn revoked_credential_rejects_requests_and_reauthentication() {
    runtime().block_on(async {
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
                ClientMessage::Auth(AuthRequest::pairing_token(hello(), None, token.secret_bytes())),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        let ServerMessage::Accepted(mut paired) = paired.message else {
            panic!("expected paired response")
        };
        let mut issued = paired.credential.take().unwrap();
        let credential_id = issued.credential_id().unwrap();
        let secret = issued.take_secret().unwrap();
        assert!(session.is_authenticated());

        assert!(auth.lock().unwrap().revoke(&credential_id));
        let reply = session
            .receive(request("after-revoke", list_request_body()), &auth, &ListHandler, Duration::from_secs(1))
            .await;
        let ServerMessage::Response(envelope) = reply.message else {
            panic!("expected error response")
        };
        assert!(
            matches!(envelope.body, ResponseBody::Error(ref error) if error.code.as_str() == UNAUTHORIZED)
        );
        assert!(reply.close);

        let mut reconnected = ConnectionSession::new();
        let reply = reconnected
            .receive(
                ClientMessage::Auth(AuthRequest::device_token(hello(), Some(workspace), &credential_id, &secret)),
                &auth,
                &ListHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(reply.message, ServerMessage::Error(_)));
        assert!(reply.close);
        assert!(!reconnected.is_authenticated());
    });
}

/// 切替が成功すると grant の接続先が張り替わり、旧 Workspace は以後拒否される。
#[test]
fn successful_workspace_switch_retargets_the_grant() {
    runtime().block_on(async {
        let switch = CapabilityId::try_new(capability::WORKSPACES_SWITCH).unwrap();
        let connect = CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap();
        let files = CapabilityId::try_new(capability::FILES_READ).unwrap();
        let capabilities = CapabilitySet::try_new([switch, connect, files]).unwrap();
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let other = WorkspaceId::try_new("workspace-2").unwrap();
        let mut auth = RemoteAuth::system(
            AuthConfig::new(
                PairingLifetime::new(Duration::from_secs(30).as_secs()).unwrap(),
                CredentialLifetime::new(Duration::from_secs(300).as_secs()).unwrap(),
            ),
            AuthPolicy::new(capabilities.clone()),
        );
        auth.set_workspace_resolver(Arc::new(FixedResolver {
            primary: workspace.clone(),
            registered: vec![workspace.clone(), other.clone()],
        }));
        auth.enable();
        let auth = Arc::new(Mutex::new(auth));
        let mut identity = hello();
        identity.requested_capabilities = capabilities;
        let token = auth
            .lock()
            .unwrap()
            .begin_user_session_pairing(workspace.clone())
            .unwrap();
        let mut session = ConnectionSession::new();
        let paired = session
            .receive(
                ClientMessage::Auth(AuthRequest::pairing_token(identity, None, token.secret_bytes())),
                &auth,
                &EchoHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(paired.message, ServerMessage::Accepted(_)));

        let switched = session
            .receive(
                request(
                    "switch",
                    RequestBody::WorkspaceConnect(protocol_wire::WorkspaceConnectRequest {
                        workspace_id: other.clone(),
                    }),
                ),
                &auth,
                &EchoHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(
            switched.message,
            ServerMessage::Response(ref envelope)
                if matches!(envelope.body, ResponseBody::WorkspaceConnect(_))
        ));
        assert!(!switched.close);

        // 切替後は旧 Workspace への要求が拒否される。
        let denied = session
            .receive(
                request(
                    "old",
                    RequestBody::FileTree(protocol_wire::FileTreeRequest {
                        workspace_id: workspace,
                        path: None,
                    }),
                ),
                &auth,
                &EchoHandler,
                Duration::from_secs(1),
            )
            .await;
        let ServerMessage::Response(envelope) = denied.message else {
            panic!("expected error response")
        };
        assert!(
            matches!(envelope.body, ResponseBody::Error(ref error) if error.code.as_str() == FORBIDDEN)
        );

        // 新しい Workspace への要求は通る。
        let allowed = session
            .receive(
                request(
                    "new",
                    RequestBody::FileTree(protocol_wire::FileTreeRequest {
                        workspace_id: other,
                        path: None,
                    }),
                ),
                &auth,
                &EchoHandler,
                Duration::from_secs(1),
            )
            .await;
        assert!(matches!(
            allowed.message,
            ServerMessage::Response(ref envelope)
                if matches!(envelope.body, ResponseBody::FileTree(_))
        ));
    });
}

/// 接続終了時に session が auth から除去され handler へ通知される。
/// server shutdown が接続を閉じる前提の cleanup を socket 無しで検証する。
#[test]
fn disconnect_removes_the_session_and_notifies_the_handler() {
    runtime().block_on(async {
        let auth = auth();
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let token = auth.lock().unwrap().begin_pairing(workspace).unwrap();
        let handler = NotifyingHandler {
            disconnected: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        let mut session = ConnectionSession::new();
        let paired = session
            .receive(
                ClientMessage::Auth(AuthRequest::pairing_token(
                    hello(),
                    None,
                    token.secret_bytes(),
                )),
                &auth,
                &handler,
                Duration::from_secs(1),
            )
            .await;
        let ServerMessage::Accepted(paired) = paired.message else {
            panic!("expected paired response")
        };
        let session_id = paired.hello.session_id.clone();

        session.disconnect(&auth, &handler);
        assert!(
            handler
                .disconnected
                .load(std::sync::atomic::Ordering::SeqCst)
        );
        assert!(
            !auth.lock().unwrap().disconnect(&session_id),
            "disconnect must have removed the session already"
        );
    });
}
