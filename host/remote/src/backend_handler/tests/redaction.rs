//! event sink が capability に応じて内容を伏せること。

use super::*;

#[test]
fn terminal_output_is_redacted_without_workspace_terminal_capability() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
    let workspace_id = WorkspaceId::try_new("workspace").unwrap();
    let terminal_id = protocol_wire::TerminalId::new("terminal-1");
    let event = EventEnvelope {
        event_sequence: protocol_wire::EventSequence::new(4),
        body: EventBody::TerminalOutput {
            workspace_id: workspace_id.clone(),
            terminal_id: terminal_id.clone(),
            event: protocol_wire::TerminalEvent::Failed("secret output".into()),
        },
    };

    let redacting = TokioEventSink {
        sender: sender.clone(),
        can_read_git: true,
        can_read_view: true,
        can_read_terminal: false,
        path_extensions: Vec::new(),
    };
    assert!(redacting.try_send(event.clone()));
    let received = receiver.try_recv().unwrap();
    assert_eq!(received.event_sequence.value(), 4);
    assert!(
        matches!(received.body, EventBody::WorkspaceChanged { workspace_id: id } if id == workspace_id),
        "権限のない Session には画面内容を伏せる"
    );

    let passing = TokioEventSink {
        sender,
        can_read_git: true,
        can_read_view: true,
        can_read_terminal: true,
        path_extensions: Vec::new(),
    };
    assert!(passing.try_send(event.clone()));
    assert_eq!(receiver.try_recv().unwrap().body, event.body);
}

#[test]
fn view_events_are_redacted_without_workspace_sync_capability() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(2);
    let workspace_id = WorkspaceId::try_new("workspace").unwrap();
    let event = EventEnvelope {
        event_sequence: protocol_wire::EventSequence::new(8),
        body: EventBody::WorkspaceViewChanged {
            workspace_id: workspace_id.clone(),
            revision: 3,
            view: Some(shared_view()),
        },
    };

    let redacting = TokioEventSink {
        sender: sender.clone(),
        can_read_git: true,
        can_read_view: false,
        can_read_terminal: true,
        path_extensions: Vec::new(),
    };
    assert!(redacting.try_send(event.clone()));
    let received = receiver.try_recv().unwrap();
    assert_eq!(received.event_sequence.value(), 8);
    let EventBody::WorkspaceViewChanged {
        workspace_id: id,
        revision,
        view,
    } = received.body
    else {
        panic!("view event をそのまま配る")
    };
    assert_eq!(id, workspace_id);
    assert_eq!(revision, 3);
    assert!(view.is_none(), "権限のない Session には内容を伏せる");

    let passing = TokioEventSink {
        sender,
        can_read_git: true,
        can_read_view: true,
        can_read_terminal: true,
        path_extensions: Vec::new(),
    };
    assert!(passing.try_send(event));
    let received = receiver.try_recv().unwrap();
    let EventBody::WorkspaceViewChanged { view, .. } = received.body else {
        panic!("view event をそのまま配る")
    };
    assert_eq!(view, Some(shared_view()));
}
