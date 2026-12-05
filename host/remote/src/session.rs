use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use protocol_wire::{
    AcceptedResponse, AuthProof, AuthRequest, CREDENTIAL_EXPIRED, CURRENT_PROTOCOL, ClientMessage,
    ErrorCode, FORBIDDEN, HOST_MISMATCH, HelloRequest, HelloResponse, INTERNAL, INVALID_REQUEST,
    IssuedCredential, OidcProof, PROTOCOL_ERROR, ProtocolError, ProtocolRange, RATE_LIMITED,
    RequestBody, RequestEnvelope, RequestId, ResponseBody, ResponseEnvelope, ServerMessage,
    UNAUTHORIZED, WORKSPACE_MISMATCH, WORKSPACE_UNAVAILABLE, WorkspaceId,
};

use crate::{
    AccessError, AuthError, CredentialHandle, PairingToken, RemoteAuth, RemoteRequestHandler,
    SessionGrant, protocol_error, secret::SECRET_BYTES,
};

pub type SharedRemoteAuth = Arc<Mutex<RemoteAuth>>;

pub(crate) struct SessionReply {
    pub(crate) message: ServerMessage,
    pub(crate) close: bool,
}

pub(crate) struct ConnectionSession {
    grant: Option<SessionGrant>,
    hello: Option<HelloRequest>,
    request_ids: HashSet<RequestId>,
}

const MAX_REQUESTS_PER_SESSION: usize = 65_536;

impl ConnectionSession {
    pub(crate) fn new() -> Self {
        Self {
            grant: None,
            hello: None,
            request_ids: HashSet::new(),
        }
    }

    pub(crate) fn is_authenticated(&self) -> bool {
        self.grant.is_some()
    }

    pub(crate) fn grant(&self) -> Option<&SessionGrant> {
        self.grant.as_ref()
    }

    pub(crate) async fn receive(
        &mut self,
        message: ClientMessage,
        auth: &SharedRemoteAuth,
        handler: &dyn RemoteRequestHandler,
        request_timeout: Duration,
    ) -> SessionReply {
        match (self.grant.is_some(), message) {
            (false, ClientMessage::Hello(hello)) => self.hello(hello, auth),
            (false, ClientMessage::Auth(request)) => {
                self.authenticate(request, auth, handler).await
            }
            (false, ClientMessage::Request(_)) => SessionReply {
                message: protocol_error(UNAUTHORIZED),
                close: true,
            },
            (true, ClientMessage::Request(request)) => {
                self.handle_request(request, auth, handler, request_timeout)
                    .await
            }
            (true, ClientMessage::Hello(_) | ClientMessage::Auth(_)) => SessionReply {
                message: protocol_error(PROTOCOL_ERROR),
                close: true,
            },
        }
    }

    fn hello(&mut self, hello: HelloRequest, auth: &SharedRemoteAuth) -> SessionReply {
        if negotiate(&hello).is_err() {
            return protocol_rejected();
        }
        let required = match auth.lock() {
            Ok(auth) => auth.auth_required(),
            // 認証状態を読めない Host は方式を提示できない。代替の方式を捏造しない。
            Err(_) => return internal_error(),
        };
        self.hello = Some(hello);
        SessionReply {
            message: ServerMessage::AuthRequired(required),
            close: false,
        }
    }

    pub(crate) fn disconnect(
        &mut self,
        auth: &SharedRemoteAuth,
        handler: &dyn RemoteRequestHandler,
    ) {
        let Some(grant) = self.grant.take() else {
            return;
        };
        handler.disconnect(&grant);
        if let Ok(mut auth) = auth.lock() {
            auth.disconnect(grant.session_id());
        }
    }

    fn hello_matches(&self, hello: &HelloRequest) -> bool {
        self.hello
            .as_ref()
            .is_none_or(|expected| expected.client_id == hello.client_id)
    }

    /// 統一ネゴシエーション。認証方式ごとの材料だけを `AuthProof` で受け取り、
    /// 認証後の Session 処理は方式を知らない。
    async fn authenticate(
        &mut self,
        request: AuthRequest,
        auth: &SharedRemoteAuth,
        handler: &dyn RemoteRequestHandler,
    ) -> SessionReply {
        if !self.hello_matches(&request.hello) {
            return protocol_rejected();
        }
        let protocol = match negotiate(&request.hello) {
            Ok(protocol) => protocol,
            Err(_) => return protocol_rejected(),
        };
        let AuthRequest {
            hello,
            workspace_id,
            host_id,
            auth: proof,
        } = request;
        match proof {
            AuthProof::PairingToken(mut proof) => {
                let token = match proof.take_token() {
                    Ok(token) => token,
                    Err(_) => return authentication_rejected(),
                };
                self.complete_pairing(protocol, hello, workspace_id, token, auth)
                    .await
            }
            AuthProof::DeviceToken(mut proof) => {
                let credential_id = match proof.credential_id() {
                    Ok(id) => id,
                    Err(_) => return authentication_rejected(),
                };
                let mut secret = match proof.take_secret() {
                    Ok(secret) => secret,
                    Err(_) => return authentication_rejected(),
                };
                let credential = CredentialHandle::from_parts(credential_id, &mut secret);
                self.complete_device_token(protocol, hello, credential, workspace_id, host_id, auth)
                    .await
            }
            AuthProof::Oidc(proof) => {
                self.complete_oidc(protocol, hello, proof, workspace_id, handler, auth)
            }
        }
    }

    /// 初回ペアリング。発行した端末トークンを応答に含める。
    async fn complete_pairing(
        &mut self,
        protocol: protocol_wire::ProtocolVersion,
        hello: HelloRequest,
        workspace_id: Option<WorkspaceId>,
        mut token_bytes: [u8; SECRET_BYTES],
        auth: &SharedRemoteAuth,
    ) -> SessionReply {
        let token = PairingToken::from_secret_bytes(&mut token_bytes);
        let auth_for_worker = auth.clone();
        let requested_capabilities = hello.requested_capabilities.clone();
        let result = tokio::task::spawn_blocking(move || {
            auth_for_worker
                .lock()
                .map_err(|_| AuthError::CredentialUnavailable)
                .and_then(|mut auth| {
                    auth.complete_pairing_and_authenticate(
                        &token,
                        &hello,
                        workspace_id.as_ref(),
                        &requested_capabilities,
                    )
                })
        })
        .await
        .unwrap_or(Err(AuthError::CredentialUnavailable));
        let (credential, grant) = match result {
            Ok(result) => result,
            Err(error) => return authentication_failure(error),
        };
        let response = AcceptedResponse::new(server_hello(protocol, &grant, auth)).with_credential(
            IssuedCredential::new(credential.id(), credential.secret_bytes()),
        );
        self.hello = None;
        self.grant = Some(grant);
        SessionReply {
            message: ServerMessage::Accepted(response),
            close: false,
        }
    }

    /// 登録済み端末トークン。発行済みの credential を使う。
    async fn complete_device_token(
        &mut self,
        protocol: protocol_wire::ProtocolVersion,
        hello: HelloRequest,
        credential: CredentialHandle,
        workspace_id: Option<WorkspaceId>,
        host_id: Option<String>,
        auth: &SharedRemoteAuth,
    ) -> SessionReply {
        let auth_for_worker = auth.clone();
        let client_id = hello.client_id.clone();
        let result = tokio::task::spawn_blocking(move || {
            let mut auth = auth_for_worker
                .lock()
                .map_err(|_| AuthError::CredentialUnavailable)?;
            let grant = match workspace_id.as_ref() {
                Some(workspace_id) => auth.authenticate_with_host(
                    &credential,
                    &client_id,
                    workspace_id,
                    host_id.as_deref(),
                ),
                None => {
                    auth.authenticate_auto_with_host(&credential, &client_id, host_id.as_deref())
                }
            }?;
            auth.persist_state()?;
            Ok(grant)
        })
        .await
        .unwrap_or(Err(AuthError::CredentialUnavailable));
        let grant = match result {
            Ok(grant) => grant,
            Err(error) => return authentication_failure(error),
        };
        let hello = server_hello(protocol, &grant, auth);
        self.hello = None;
        self.grant = Some(grant);
        SessionReply {
            message: ServerMessage::Accepted(AcceptedResponse::new(hello)),
            close: false,
        }
    }

    /// OIDC の ID Token。検証済み subject を応答に残す。
    fn complete_oidc(
        &mut self,
        protocol: protocol_wire::ProtocolVersion,
        hello: HelloRequest,
        proof: OidcProof,
        workspace_id: Option<WorkspaceId>,
        handler: &dyn RemoteRequestHandler,
        auth: &SharedRemoteAuth,
    ) -> SessionReply {
        let workspace_id = match workspace_id {
            Some(workspace_id) => workspace_id,
            None => match handler.default_workspace() {
                Some(workspace_id) => workspace_id,
                None => return authentication_rejected(),
            },
        };
        let (grant, subject) = match auth
            .lock()
            .map_err(|_| AuthError::OidcUnavailable)
            .and_then(|mut auth| {
                auth.authenticate_oidc(
                    proof.id_token(),
                    &hello,
                    &workspace_id,
                    &hello.requested_capabilities,
                )
            }) {
            Ok(result) => result,
            Err(_) => return authentication_rejected(),
        };
        let mut response_hello = server_hello(protocol, &grant, auth);
        response_hello.subject = Some(subject);
        self.hello = None;
        self.grant = Some(grant);
        SessionReply {
            message: ServerMessage::Accepted(AcceptedResponse::new(response_hello)),
            close: false,
        }
    }

    async fn handle_request(
        &mut self,
        request: RequestEnvelope,
        auth: &SharedRemoteAuth,
        handler: &dyn RemoteRequestHandler,
        request_timeout: Duration,
    ) -> SessionReply {
        if self.request_ids.len() >= MAX_REQUESTS_PER_SESSION {
            return SessionReply {
                message: ServerMessage::Response(error_response(&request, RATE_LIMITED)),
                close: true,
            };
        }
        if !self.request_ids.insert(request.request_id.clone()) {
            return SessionReply {
                message: ServerMessage::Response(error_response(&request, INVALID_REQUEST)),
                close: false,
            };
        }
        let grant = self
            .grant
            .as_ref()
            .expect("authenticated branch must contain a grant");
        // 接続中の Workspace 以外へ移る要求だけを切替として扱う。同じ Workspace への
        // 接続し直しは切替権限を要さない。
        let switching = matches!(
            &request.body,
            RequestBody::WorkspaceConnect(connect) if &connect.workspace_id != grant.workspace_id()
        );
        let access = auth
            .lock()
            .map_err(|_| AccessError::Authentication(AuthError::CredentialUnavailable))
            .and_then(|auth| auth.authorize_request(grant, &request.body));
        if let Err(error) = access {
            return access_rejected(&request, error);
        }
        let grant = grant.clone();

        let response = match tokio::time::timeout(
            request_timeout,
            handler.handle(grant.clone(), request.clone()),
        )
        .await
        {
            Ok(response) => response,
            Err(_) => {
                let mut response = error_response(&request, INTERNAL);
                if let ResponseBody::Error(error) = &mut response.body {
                    error.retryable = true;
                }
                // Workspace 切替は runtime に適用済みか判別できない。grant を古いまま
                // 使い続けると attachment と食い違うため、Session を閉じて再認証させる。
                return SessionReply {
                    message: ServerMessage::Response(response),
                    close: switching,
                };
            }
        };
        if !response.matches_request(&request) {
            return SessionReply {
                message: ServerMessage::Response(error_response(&request, INTERNAL)),
                close: false,
            };
        }
        // 切替が成功した場合だけ、以後の要求を新しい Workspace で認可する。
        if switching
            && matches!(response.body, ResponseBody::WorkspaceConnect(_))
            && let RequestBody::WorkspaceConnect(connect) = &request.body
        {
            self.grant = Some(grant.with_workspace(connect.workspace_id.clone()));
            if let Ok(mut auth) = auth.lock() {
                auth.commit_workspace_switch(grant.session_id(), &connect.workspace_id);
            }
        }
        SessionReply {
            message: ServerMessage::Response(response),
            close: false,
        }
    }
}

fn negotiate(
    hello: &protocol_wire::HelloRequest,
) -> Result<protocol_wire::ProtocolVersion, protocol_wire::VersionMismatch> {
    ProtocolRange::exact(CURRENT_PROTOCOL).negotiate(hello.protocol)
}

fn internal_error() -> SessionReply {
    SessionReply {
        message: protocol_error(INTERNAL),
        close: true,
    }
}

fn protocol_rejected() -> SessionReply {
    SessionReply {
        message: protocol_error(PROTOCOL_ERROR),
        close: true,
    }
}

fn server_hello(
    protocol: protocol_wire::ProtocolVersion,
    grant: &SessionGrant,
    auth: &SharedRemoteAuth,
) -> HelloResponse {
    let host = auth
        .lock()
        .map(|auth| (auth.host_id(), auth.host_name()))
        .unwrap_or_default();
    HelloResponse {
        protocol,
        session_id: grant.session_id().clone(),
        granted_capabilities: grant.capabilities().clone(),
        subject: None,
        host_id: host.0,
        host_name: host.1,
        workspace_id: Some(grant.workspace_id().clone()),
    }
}

fn authentication_rejected() -> SessionReply {
    SessionReply {
        message: protocol_error(UNAUTHORIZED),
        close: true,
    }
}

fn authentication_failure(error: AuthError) -> SessionReply {
    let code = match error {
        AuthError::CredentialExpired => CREDENTIAL_EXPIRED,
        AuthError::WorkspaceMismatch => WORKSPACE_MISMATCH,
        AuthError::WorkspaceUnavailable => WORKSPACE_UNAVAILABLE,
        AuthError::HostMismatch => HOST_MISMATCH,
        _ => UNAUTHORIZED,
    };
    SessionReply {
        message: protocol_error(code),
        close: true,
    }
}

fn access_rejected(request: &RequestEnvelope, error: AccessError) -> SessionReply {
    let (code, close) = match error {
        AccessError::Authentication(_) => (UNAUTHORIZED, true),
        AccessError::Authorization(_) => (FORBIDDEN, false),
    };
    SessionReply {
        message: ServerMessage::Response(error_response(request, code)),
        close,
    }
}

fn error_response(request: &RequestEnvelope, code: &str) -> ResponseEnvelope {
    ResponseEnvelope {
        request_id: request.request_id.clone(),
        body: ResponseBody::Error(ProtocolError::new(
            ErrorCode::try_new(code).expect("built-in protocol error code must be valid"),
        )),
    }
}

#[cfg(test)]
mod tests;
