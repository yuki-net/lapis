use super::*;

#[derive(Clone)]
pub(crate) struct EndpointState {
    pub(crate) auth: SharedRemoteAuth,
    pub(crate) handler: Arc<dyn RemoteRequestHandler>,
    pub(crate) limits: RemoteLimits,
    pub(crate) authentication_attempts: AuthenticationAttemptLimiter,
}

pub(super) async fn run_server(
    config: RemoteServerConfig,
    auth: SharedRemoteAuth,
    handler: Arc<dyn RemoteRequestHandler>,
    handle: Handle<SocketAddr>,
    started: mpsc::SyncSender<Result<SocketAddr, String>>,
) -> Result<(), String> {
    let state = EndpointState {
        auth,
        handler,
        limits: config.limits,
        authentication_attempts: AuthenticationAttemptLimiter::new(
            config.limits.authentication_rate_limit(),
        ),
    };
    let app = Router::new()
        .route(REMOTE_WEBSOCKET_PATH, any(upgrade_websocket))
        .with_state(state);
    let rustls = RustlsConfig::from_config(config.tls.into_inner());
    let listening_handle = handle.clone();
    let mut server = Box::pin(
        axum_server::bind_rustls(config.bind_address, rustls)
            .handle(handle)
            .serve(app.into_make_service_with_connect_info::<SocketAddr>()),
    );

    tokio::select! {
        result = &mut server => {
            let result = result.map_err(|error| error.to_string());
            let _ = started.send(result.as_ref().map(|_| config.bind_address).map_err(Clone::clone));
            result
        }
        address = listening_handle.listening() => {
            let address = address.ok_or_else(|| "remote server stopped before listening".to_owned())?;
            let _ = started.send(Ok(address));
            server.await.map_err(|error| error.to_string())
        }
    }
}

async fn upgrade_websocket(
    State(state): State<EndpointState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    websocket: WebSocketUpgrade,
) -> Response {
    if !state
        .authentication_attempts
        .allows(peer.ip(), StdInstant::now())
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "authentication temporarily blocked",
        )
            .into_response();
    }
    let websocket = websocket.protocols([REMOTE_WEBSOCKET_PROTOCOL]);
    if websocket.selected_protocol().is_none() {
        return (
            StatusCode::BAD_REQUEST,
            "missing Snowfairy WebSocket protocol",
        )
            .into_response();
    }
    websocket
        .max_frame_size(state.limits.max_frame_size().bytes())
        .max_message_size(state.limits.max_message_size().bytes())
        .on_upgrade(move |socket| handle_socket(RemoteSocket::WebSocket(socket), state, peer))
}

pub(crate) async fn handle_socket(
    mut socket: RemoteSocket,
    state: EndpointState,
    peer: SocketAddr,
) {
    let mut connection = ConnectionGuard::new(
        ConnectionSession::new(),
        state.auth.clone(),
        state.handler.clone(),
    );
    let authentication_deadline =
        TokioInstant::now() + state.limits.authentication_timeout().duration();
    let mut idle_deadline = TokioInstant::now() + state.limits.idle_timeout().duration();
    let mut events: Option<RemoteEventReceiver> = None;

    loop {
        // 購読中の QUIC/WebTransport は transport 層の idle timeout に任せる。
        // WebSocket は transport 側の監視がないため、従来どおりアプリ側で切る。
        let transport_managed_idle = events.is_some() && !socket.is_websocket();
        let deadline = if !connection.session.is_authenticated() {
            Some(authentication_deadline)
        } else if transport_managed_idle {
            None
        } else {
            Some(idle_deadline)
        };
        let deadline_elapsed = async {
            match deadline {
                Some(deadline) => tokio::time::sleep_until(deadline).await,
                None => std::future::pending().await,
            }
        };
        let incoming = if let Some(events) = events.as_mut() {
            tokio::select! {
                biased;
                received = socket.recv() => match received {
                    Some(Ok(message)) => ConnectionInput::Message(message),
                    Some(Err(_)) | None => ConnectionInput::SocketClosed,
                },
                event = events.recv() => match event {
                    Some(event) => ConnectionInput::Event(event),
                    None => ConnectionInput::EventsClosed,
                },
                _ = deadline_elapsed => ConnectionInput::Timeout,
            }
        } else {
            tokio::select! {
                received = socket.recv() => match received {
                    Some(Ok(message)) => ConnectionInput::Message(message),
                    Some(Err(_)) | None => ConnectionInput::SocketClosed,
                },
                _ = deadline_elapsed => ConnectionInput::Timeout,
            }
        };
        let message = match incoming {
            ConnectionInput::Message(message) => {
                idle_deadline = TokioInstant::now() + state.limits.idle_timeout().duration();
                message
            }
            ConnectionInput::Event(event) => {
                let authorized = connection.session.grant().is_some_and(|grant| {
                    state
                        .auth
                        .lock()
                        .is_ok_and(|auth| auth.require_active_session(grant).is_ok())
                });
                if !authorized {
                    let _ = send_message(
                        &mut socket,
                        protocol_error(UNAUTHORIZED),
                        state.limits.request_timeout().duration(),
                    )
                    .await;
                    let _ = close_socket(
                        &mut socket,
                        "session expired or revoked",
                        state.limits.request_timeout().duration(),
                    )
                    .await;
                    break;
                }
                if send_message(
                    &mut socket,
                    ServerMessage::Event(event),
                    state.limits.request_timeout().duration(),
                )
                .await
                .is_err()
                {
                    break;
                }
                // event 送信も活動とみなす。WebSocket 経路では idle を延ばす。
                idle_deadline = TokioInstant::now() + state.limits.idle_timeout().duration();
                continue;
            }
            ConnectionInput::SocketClosed => break,
            ConnectionInput::EventsClosed => {
                let _ = close_socket(
                    &mut socket,
                    "event stream lagged; reconnect and request snapshot",
                    state.limits.request_timeout().duration(),
                )
                .await;
                break;
            }
            ConnectionInput::Timeout => {
                if !connection.session.is_authenticated() {
                    state
                        .authentication_attempts
                        .record_failure(peer.ip(), StdInstant::now());
                    let _ = send_message(
                        &mut socket,
                        protocol_error(UNAUTHORIZED),
                        state.limits.request_timeout().duration(),
                    )
                    .await;
                }
                let _ = close_socket(
                    &mut socket,
                    "connection timeout",
                    state.limits.request_timeout().duration(),
                )
                .await;
                break;
            }
        };

        let client_message = match message {
            Message::Text(text) => match serde_json::from_str::<ClientMessage>(text.as_str()) {
                Ok(message) => message,
                Err(_) => {
                    if !connection.session.is_authenticated() {
                        state
                            .authentication_attempts
                            .record_failure(peer.ip(), StdInstant::now());
                    }
                    let _ = send_message(
                        &mut socket,
                        protocol_error(PROTOCOL_ERROR),
                        state.limits.request_timeout().duration(),
                    )
                    .await;
                    let _ = close_socket(
                        &mut socket,
                        "invalid protocol message",
                        state.limits.request_timeout().duration(),
                    )
                    .await;
                    break;
                }
            },
            Message::Ping(_) | Message::Pong(_) => continue,
            Message::Close(_) => break,
            Message::Binary(_) => {
                if !connection.session.is_authenticated() {
                    state
                        .authentication_attempts
                        .record_failure(peer.ip(), StdInstant::now());
                }
                let _ = send_message(
                    &mut socket,
                    protocol_error(PROTOCOL_ERROR),
                    state.limits.request_timeout().duration(),
                )
                .await;
                let _ = close_socket(
                    &mut socket,
                    "binary messages are not supported",
                    state.limits.request_timeout().duration(),
                )
                .await;
                break;
            }
        };

        let was_authenticated = connection.session.is_authenticated();
        let mut reply = connection
            .session
            .receive(
                client_message,
                &state.auth,
                state.handler.as_ref(),
                state.limits.request_timeout().duration(),
            )
            .await;
        if !was_authenticated && connection.session.is_authenticated() {
            state.authentication_attempts.record_success(peer.ip());
            idle_deadline = TokioInstant::now() + state.limits.idle_timeout().duration();
        } else if !was_authenticated && reply.close {
            state
                .authentication_attempts
                .record_failure(peer.ip(), StdInstant::now());
        }
        if matches!(
            &reply.message,
            ServerMessage::Response(ResponseEnvelope {
                body: ResponseBody::WorkspaceConnect(_),
                ..
            })
        ) {
            let grant = connection
                .session
                .grant()
                .expect("workspace response requires an authenticated session")
                .clone();
            match timeout(
                state.limits.request_timeout().duration(),
                state.handler.subscribe(grant),
            )
            .await
            {
                Ok(Ok(receiver)) => events = receiver,
                Ok(Err(_)) | Err(_) => {
                    reply.message = subscription_error(&reply.message);
                    reply.close = true;
                }
            }
        } else if matches!(
            &reply.message,
            ServerMessage::Response(ResponseEnvelope {
                body: ResponseBody::WorkspaceClose(_),
                ..
            })
        ) {
            // `workspace.close` は Session を終了させない。購読だけを外し、次の
            // `workspace.connect` で張り直す。event 連番は Workspace ごとに独立して
            // いるため、Client 側も connect で系列を切り替える。
            events = None;
        }
        if send_message(
            &mut socket,
            reply.message,
            state.limits.request_timeout().duration(),
        )
        .await
        .is_err()
        {
            break;
        }
        if reply.close {
            let _ = close_socket(
                &mut socket,
                "request rejected",
                state.limits.request_timeout().duration(),
            )
            .await;
            break;
        }
    }

    connection.disconnect();
}

enum ConnectionInput {
    Message(Message),
    Event(EventEnvelope),
    SocketClosed,
    EventsClosed,
    Timeout,
}

fn subscription_error(message: &ServerMessage) -> ServerMessage {
    let request_id = match message {
        ServerMessage::Response(response) => response.request_id.clone(),
        _ => return protocol_error(INTERNAL),
    };
    ServerMessage::Response(ResponseEnvelope {
        request_id,
        body: ResponseBody::Error(ProtocolError::new(
            ErrorCode::try_new(INTERNAL).expect("built-in error code must be valid"),
        )),
    })
}

async fn send_message(
    socket: &mut RemoteSocket,
    message: ServerMessage,
    send_timeout: Duration,
) -> Result<(), ()> {
    let json = serde_json::to_string(&message).map_err(|_| ())?;
    timeout(send_timeout, socket.send(Message::Text(json.into())))
        .await
        .map_err(|_| ())?
        .map_err(|_| ())
}

async fn close_socket(
    socket: &mut RemoteSocket,
    reason: &'static str,
    send_timeout: Duration,
) -> Result<(), ()> {
    timeout(
        send_timeout,
        socket.send(Message::Close(Some(CloseFrame {
            code: close_code::POLICY,
            reason: reason.into(),
        }))),
    )
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

struct ConnectionGuard {
    session: ConnectionSession,
    auth: SharedRemoteAuth,
    handler: Arc<dyn RemoteRequestHandler>,
}

impl ConnectionGuard {
    fn new(
        session: ConnectionSession,
        auth: SharedRemoteAuth,
        handler: Arc<dyn RemoteRequestHandler>,
    ) -> Self {
        Self {
            session,
            auth,
            handler,
        }
    }

    fn disconnect(&mut self) {
        self.session.disconnect(&self.auth, self.handler.as_ref());
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.disconnect();
    }
}
