use protocol_wire::SessionId;

use super::*;
use protocol_types::terminal::{TerminalKey, TerminalKeyEvent, TerminalRevision, TerminalScreen};
use std::time::{Duration, Instant};

fn dispatch(
    host: &BackendHost,
    session: &SessionId,
    workspace: &WorkspaceId,
    body: RequestBody,
) -> TerminalResponse {
    // Client と同じ envelope を通して wire の往復を検証する。
    let envelope = protocol_wire::RequestEnvelope {
        request_id: protocol_wire::RequestId::try_new("terminal-request").unwrap(),
        body,
    };
    let encoded = serde_json::to_string(&envelope).unwrap();
    let decoded: protocol_wire::RequestEnvelope = serde_json::from_str(&encoded).unwrap();
    let RequestBody::Terminal(request) = decoded.body else {
        panic!("expected a terminal request");
    };
    let response = super::dispatch(host, session, workspace, request);
    let ResponseBody::Terminal(response) = response else {
        panic!("terminal request failed: {response:?}");
    };
    let response = protocol_wire::ResponseEnvelope {
        request_id: envelope.request_id,
        body: ResponseBody::Terminal(response),
    };
    let encoded = serde_json::to_string(&response).unwrap();
    assert!(
        !encoded.contains(&host_root(host, workspace).to_string_lossy().into_owned()),
        "wire response must not contain a host path: {encoded}"
    );
    let decoded: protocol_wire::ResponseEnvelope = serde_json::from_str(&encoded).unwrap();
    let ResponseBody::Terminal(response) = decoded.body else {
        panic!("expected a terminal response");
    };
    response
}

fn host_root(host: &BackendHost, workspace: &WorkspaceId) -> PathBuf {
    host.workspace_root(workspace)
        .expect("workspace is registered")
}

struct Screen {
    model: TerminalScreen,
    revision: TerminalRevision,
}

impl Screen {
    fn apply(&mut self, events: Vec<TerminalEvent>) {
        for event in events {
            match event {
                TerminalEvent::Delta(delta) if delta.revision == self.revision + 1 => {
                    self.model.apply_delta(&delta).unwrap();
                    self.revision = delta.revision;
                }
                TerminalEvent::Snapshot(snapshot) if snapshot.revision >= self.revision => {
                    self.model = snapshot.screen;
                    self.revision = snapshot.revision;
                }
                _ => {}
            }
        }
    }
}

fn poll(
    host: &BackendHost,
    session: &SessionId,
    workspace: &WorkspaceId,
    id: &TerminalId,
    screen: &mut Screen,
) -> String {
    let response = dispatch(
        host,
        session,
        workspace,
        RequestBody::Terminal(TerminalRequest::Poll {
            workspace_id: workspace.clone(),
            id: id.clone(),
        }),
    );
    let TerminalResponse::Events { events } = response else {
        panic!("expected poll events");
    };
    screen.apply(events);
    screen.model.plain_text()
}

#[test]
fn embedded_host_terminals_start_and_read_a_session_through_the_wire() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let host = BackendHost::start().unwrap();
    let workspace = host.register_workspace(&root).unwrap();
    let session = SessionId::try_new("terminal-test-session").unwrap();

    let profiles = match dispatch(
        &host,
        &session,
        &workspace,
        RequestBody::Terminal(TerminalRequest::Profiles {
            workspace_id: workspace.clone(),
            cwd: None,
        }),
    ) {
        TerminalResponse::Profiles { profiles } => profiles,
        _ => panic!("expected profiles"),
    };
    let profile = profiles.default.clone().expect("default profile is set");
    assert!(profiles.find(&profile).is_some());

    let id = match dispatch(
        &host,
        &session,
        &workspace,
        RequestBody::Terminal(TerminalRequest::StartProfile {
            workspace_id: workspace.clone(),
            cwd: None,
            columns: 160,
            rows: 40,
            profile: Some(profile),
        }),
    ) {
        TerminalResponse::Started { id } => id,
        _ => panic!("expected a started terminal"),
    };

    let snapshot = match dispatch(
        &host,
        &session,
        &workspace,
        RequestBody::Terminal(TerminalRequest::Attach {
            workspace_id: workspace.clone(),
            cwd: None,
            id: id.clone(),
        }),
    ) {
        TerminalResponse::Attached { snapshot } => snapshot,
        _ => panic!("expected an attached terminal"),
    };
    assert!(
        snapshot.cwd.as_os_str().is_empty(),
        "the root snapshot path must stay workspace-relative"
    );
    let mut screen = Screen {
        model: snapshot.screen,
        revision: snapshot.revision,
    };

    // ConPTY の初期化問い合わせが終わるまで待ってから入力する。
    let deadline = Instant::now() + Duration::from_secs(10);
    while screen.model.plain_text().trim().is_empty() {
        poll(&host, &session, &workspace, &id, &mut screen);
        assert!(Instant::now() < deadline, "terminal did not become ready");
        std::thread::sleep(Duration::from_millis(20));
    }
    for input in [
        TerminalInput::Text("echo snowfairy-wire".to_owned()),
        TerminalInput::Key(TerminalKeyEvent {
            key: TerminalKey::Enter,
            modifiers: Default::default(),
        }),
    ] {
        let TerminalResponse::Completed = dispatch(
            &host,
            &session,
            &workspace,
            RequestBody::Terminal(TerminalRequest::Input {
                workspace_id: workspace.clone(),
                id: id.clone(),
                input,
            }),
        ) else {
            panic!("expected a completed input");
        };
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let text = poll(&host, &session, &workspace, &id, &mut screen);
        if text.contains("snowfairy-wire") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "terminal output did not contain the typed line: {text:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    let TerminalResponse::Completed = dispatch(
        &host,
        &session,
        &workspace,
        RequestBody::Terminal(TerminalRequest::Terminate {
            workspace_id: workspace.clone(),
            id: id.clone(),
        }),
    ) else {
        panic!("expected a completed termination");
    };
    let list = match dispatch(
        &host,
        &session,
        &workspace,
        RequestBody::Terminal(TerminalRequest::List {
            workspace_id: workspace.clone(),
            cwd: None,
        }),
    ) {
        TerminalResponse::Sessions { sessions } => sessions,
        _ => panic!("expected sessions"),
    };
    assert!(list.is_empty());
}

#[test]
fn remote_terminal_requests_are_rejected_for_another_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let host = BackendHost::start().unwrap();
    let workspace = host.register_workspace(directory.path()).unwrap();
    let other = WorkspaceId::try_new("workspace-other").unwrap();
    let session = SessionId::try_new("terminal-test-session").unwrap();
    let response = super::dispatch(
        &host,
        &session,
        &workspace,
        TerminalRequest::List {
            workspace_id: other,
            cwd: None,
        },
    );
    let ResponseBody::Error(error) = response else {
        panic!("expected a workspace mismatch");
    };
    assert_eq!(error.code.as_str(), protocol_wire::WORKSPACE_MISMATCH);
}
