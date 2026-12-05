//! Rust を正本とした wire fixture。
//!
//! wire DTO の serde 表現を JSON 文字列で固定し、契約の差分を検出する。

use protocol_wire::{
    AcceptedResponse, AuthMethod, AuthRequest, AuthRequired, CURRENT_PROTOCOL, ClientId,
    ClientKind, ClientMessage, CredentialId, ErrorCode, EventBody, EventEnvelope, EventSequence,
    HelloRequest, HelloResponse, HostInviteResponse, INVALID_REQUEST, IssuedCredential,
    OidcClientConfig, ProtocolError, ProtocolRange, RequestBody, RequestEnvelope, RequestId,
    ServerMessage, SessionId, WorkspaceId, WorkspaceListRequest,
};

const CLIENT_HELLO: &str = r#"{"protocol":{"major":0,"minimum_minor":17,"maximum_minor":17},"client_id":"mobile-1","client_name":"Mobile","client_kind":"android","requested_capabilities":[]}"#;
const AUTHENTICATE: &str = r#"{"type":"auth","payload":{"hello":{"protocol":{"major":0,"minimum_minor":17,"maximum_minor":17},"client_id":"mobile-1","client_name":"Mobile","client_kind":"android","requested_capabilities":[]},"workspace_id":"workspace-1","auth":{"method":"device_token","proof":{"credential_id":"0123456789abcdef0123456789abcdef","secret":"abababababababababababababababababababababababababababababababab"}}}}"#;
const OIDC: &str = r#"{"type":"auth","payload":{"hello":{"protocol":{"major":0,"minimum_minor":17,"maximum_minor":17},"client_id":"mobile-1","client_name":"Mobile","client_kind":"android","requested_capabilities":[]},"workspace_id":"workspace-1","auth":{"method":"oidc","proof":{"id_token":"test-token"}}}}"#;
const AUTH_REQUIRED: &str = r#"{"type":"auth.required","payload":{"methods":["pairing_token","device_token","oidc"],"host_id":"host-1","host_name":"workstation","oidc":{"issuer":"https://idp.example","client_id":"snowfairy","scopes":["openid","profile"]}}}"#;
const REQUEST_ENVELOPE: &str = r#"{"request_id":"request-1","type":"workspace.list","payload":{}}"#;
const EVENT_ENVELOPE: &str =
    r#"{"event_sequence":7,"type":"workspace.changed","payload":{"workspace_id":"workspace-1"}}"#;
const PROTOCOL_ERROR: &str =
    r#"{"type":"error","payload":{"code":"invalid_request","retryable":false}}"#;
/// Host が認証済みの Local 接続へ返す招待。封筒（リンク）の組み立ては Client が行う。
const HOST_INVITE: &str = r#"{"token":"abababababababababababababababababababababababababababababababab","address":"100.64.1.23:4787","server_name":"snowfairy-host","certificate_sha256":"cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd","host_name":"workstation","workspace_id":"workspace-1","expires_at":1700000000}"#;
const PAIRED_RESPONSE: &str = r#"{"type":"auth.accepted","payload":{"hello":{"protocol":{"major":0,"minor":17},"session_id":"session-1","granted_capabilities":[]},"credential":{"credential_id":"0123456789abcdef0123456789abcdef","secret":"cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd"}}}"#;
/// view state 共有の wire 形式。Rust 側だけで固定する。
const VIEW_SUBSCRIBE: &str = r#"{"request_id":"request-2","type":"workspace.view.subscribe","payload":{"workspace_id":"workspace-1"}}"#;
const VIEW_UPDATE: &str = r#"{"request_id":"request-3","type":"workspace.view.update","payload":{"workspace_id":"workspace-1","view":{"open_documents":[],"active_path":null,"active_document_id":null}}}"#;
const VIEW_CHANGED: &str = r#"{"event_sequence":8,"type":"workspace.view_changed","payload":{"workspace_id":"workspace-1","revision":3,"view":{"open_documents":[{"document_id":"document-1","path":"src/main.rs","cursor_char":4,"selection_start":0,"selection_end":0,"scroll_x":0.0,"scroll_y":12.5}],"active_path":"src/main.rs","active_document_id":"document-1"}}}"#;

fn hello() -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new("mobile-1").unwrap(),
        client_name: "Mobile".to_owned(),
        client_kind: ClientKind::Android,
        requested_capabilities: Default::default(),
    }
}

#[test]
fn client_hello_matches_wire_fixture() {
    let json = serde_json::to_string(&hello()).unwrap();
    assert_eq!(json, CLIENT_HELLO);
}

#[test]
fn device_token_message_matches_wire_fixture() {
    let credential = CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap();
    let request = AuthRequest::device_token(
        hello(),
        Some(WorkspaceId::try_new("workspace-1").unwrap()),
        &credential,
        &[0xab; 32],
    );
    let json = serde_json::to_string(&ClientMessage::Auth(request)).unwrap();
    assert_eq!(json, AUTHENTICATE);
}

#[test]
fn oidc_message_matches_wire_fixture() {
    let request = AuthRequest::oidc(
        hello(),
        Some(WorkspaceId::try_new("workspace-1").unwrap()),
        "test-token".to_owned(),
    );
    let json = serde_json::to_string(&ClientMessage::Auth(request)).unwrap();
    assert_eq!(json, OIDC);
}

#[test]
fn pairing_token_message_uses_the_same_frame() {
    let request = AuthRequest::pairing_token(hello(), None, &[0x11; 32]);
    let json = serde_json::to_string(&ClientMessage::Auth(request)).unwrap();
    assert!(
        json.starts_with(r#"{"type":"auth","payload":{"hello":"#),
        "{json}"
    );
    assert!(
        json.contains(r#""auth":{"method":"pairing_token","proof":"#),
        "{json}"
    );
}

#[test]
fn auth_required_matches_wire_fixture() {
    let message = ServerMessage::AuthRequired(AuthRequired {
        methods: vec![
            AuthMethod::PairingToken,
            AuthMethod::DeviceToken,
            AuthMethod::Oidc,
        ],
        host_id: Some("host-1".to_owned()),
        host_name: Some("workstation".to_owned()),
        oidc: Some(OidcClientConfig {
            issuer: "https://idp.example".to_owned(),
            client_id: "snowfairy".to_owned(),
            scopes: vec!["openid".to_owned(), "profile".to_owned()],
        }),
    });
    let json = serde_json::to_string(&message).unwrap();
    assert_eq!(json, AUTH_REQUIRED);
    let decoded: ServerMessage = serde_json::from_str(&json).unwrap();
    assert_eq!(serde_json::to_string(&decoded).unwrap(), AUTH_REQUIRED);
}

#[test]
fn auth_required_without_host_identity_is_still_readable() {
    let message: ServerMessage = serde_json::from_str(
        r#"{"type":"auth.required","payload":{"methods":["pairing_token","device_token"]}}"#,
    )
    .unwrap();
    let ServerMessage::AuthRequired(required) = message else {
        panic!("expected auth.required");
    };
    assert_eq!(
        required.methods,
        vec![AuthMethod::PairingToken, AuthMethod::DeviceToken]
    );
    assert_eq!(required.host_id, None);
    assert_eq!(required.host_name, None);
    assert_eq!(required.oidc, None);
    assert_eq!(
        serde_json::to_string(&ServerMessage::AuthRequired(required)).unwrap(),
        r#"{"type":"auth.required","payload":{"methods":["pairing_token","device_token"]}}"#
    );
}

#[test]
fn request_envelope_matches_wire_fixture() {
    let request = RequestEnvelope {
        request_id: RequestId::try_new("request-1").unwrap(),
        body: RequestBody::WorkspaceList(WorkspaceListRequest::default()),
    };
    let json = serde_json::to_string(&request).unwrap();
    assert_eq!(json, REQUEST_ENVELOPE);
}

#[test]
fn event_envelope_matches_wire_fixture() {
    let event = EventEnvelope {
        event_sequence: EventSequence::new(7),
        body: EventBody::WorkspaceChanged {
            workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
        },
    };
    let json = serde_json::to_string(&event).unwrap();
    assert_eq!(json, EVENT_ENVELOPE);
}

#[test]
fn view_state_messages_match_the_documented_wire_shape() {
    let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();

    let subscribe = RequestEnvelope {
        request_id: RequestId::try_new("request-2").unwrap(),
        body: RequestBody::WorkspaceViewSubscribe(protocol_wire::WorkspaceViewSubscribeRequest {
            workspace_id: workspace_id.clone(),
        }),
    };
    assert_eq!(serde_json::to_string(&subscribe).unwrap(), VIEW_SUBSCRIBE);

    let update = RequestEnvelope {
        request_id: RequestId::try_new("request-3").unwrap(),
        body: RequestBody::WorkspaceViewUpdate(protocol_wire::WorkspaceViewUpdateRequest {
            workspace_id: workspace_id.clone(),
            view: protocol_wire::WorkspaceView {
                open_documents: Vec::new(),
                active_path: None,
                active_document_id: None,
            },
        }),
    };
    assert_eq!(serde_json::to_string(&update).unwrap(), VIEW_UPDATE);

    let path = protocol_wire::WorkspaceRelativePath::parse("src/main.rs").unwrap();
    let document_id = protocol_types::editor_core::DocumentId::new("document-1");
    let event = EventEnvelope {
        event_sequence: EventSequence::new(8),
        body: EventBody::WorkspaceViewChanged {
            workspace_id,
            revision: 3,
            view: Some(protocol_wire::WorkspaceView {
                open_documents: vec![protocol_wire::WorkspaceDocumentView {
                    document_id: Some(document_id.clone()),
                    path: Some(path.clone()),
                    cursor_char: 4,
                    selection_start: 0,
                    selection_end: 0,
                    scroll_x: 0.0,
                    scroll_y: 12.5,
                }],
                active_path: Some(path),
                active_document_id: Some(document_id),
            }),
        },
    };
    assert_eq!(serde_json::to_string(&event).unwrap(), VIEW_CHANGED);
}

#[test]
fn protocol_error_matches_wire_fixture() {
    let error = ProtocolError::new(ErrorCode::try_new(INVALID_REQUEST).unwrap());
    let json = serde_json::to_string(&ServerMessage::Error(error)).unwrap();
    assert_eq!(json, PROTOCOL_ERROR);
}

#[test]
fn host_invite_matches_wire_fixture() {
    let response = HostInviteResponse {
        token: "ab".repeat(32),
        address: "100.64.1.23:4787".to_owned(),
        server_name: "snowfairy-host".to_owned(),
        certificate_sha256: "cd".repeat(32),
        host_name: "workstation".to_owned(),
        workspace_id: "workspace-1".to_owned(),
        expires_at: 1_700_000_000,
    };
    let json = serde_json::to_string(&response).unwrap();
    assert_eq!(json, HOST_INVITE);
    let decoded: HostInviteResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(serde_json::to_string(&decoded).unwrap(), HOST_INVITE);
}

#[test]
fn accepted_response_matches_wire_fixture() {
    let credential = CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap();
    let server_hello = HelloResponse {
        protocol: CURRENT_PROTOCOL,
        session_id: SessionId::try_new("session-1").unwrap(),
        granted_capabilities: Default::default(),
        subject: None,
        host_id: None,
        host_name: None,
        workspace_id: None,
    };
    let response = AcceptedResponse::new(server_hello)
        .with_credential(IssuedCredential::new(&credential, &[0xcd; 32]));
    let json = serde_json::to_string(&ServerMessage::Accepted(response)).unwrap();
    assert_eq!(json, PAIRED_RESPONSE);
}

#[test]
fn server_hello_subject_is_optional() {
    let subject = HelloResponse {
        protocol: CURRENT_PROTOCOL,
        session_id: SessionId::try_new("session-1").unwrap(),
        granted_capabilities: Default::default(),
        subject: Some("alice".to_owned()),
        host_id: None,
        host_name: Some("workstation".to_owned()),
        workspace_id: None,
    };
    let json = serde_json::to_string(&subject).unwrap();
    assert!(json.contains("\"subject\":\"alice\""));
    let without = HelloResponse {
        subject: None,
        ..subject
    };
    assert!(!serde_json::to_string(&without).unwrap().contains("subject"));
}
