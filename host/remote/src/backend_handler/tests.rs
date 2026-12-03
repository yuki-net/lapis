use std::{path::Path, sync::Arc};

use host_runtime::{BackendState, WorkspaceEntry, WorkspaceFileBackend, WorkspaceRegistration};
use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_wire::CapabilityId;
use protocol_wire::{
    CapabilitySet, DocumentCreateRequest, DocumentEncoding, EventBody, RequestBody, RequestId,
    ResponseBody, SessionId, SnapshotReason, SnapshotRequest, WorkspaceConnectRequest,
    WorkspaceDocumentView, WorkspaceId, WorkspaceRelativePath, WorkspaceView,
    WorkspaceViewSubscribeRequest, WorkspaceViewUpdateRequest,
};

use super::*;

mod search;

struct EmptyFiles;

impl DocumentRepository for EmptyFiles {
    fn read_file(&self, _path: &Path) -> Result<FileData, DocumentError> {
        Err(DocumentError::io("files are not used by this test"))
    }

    fn write_file(
        &self,
        _path: &Path,
        _content: &[u8],
        _expected: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        Err(DocumentError::io("files are not used by this test"))
    }

    fn fingerprint(&self, _path: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(None)
    }
}

impl WorkspaceFileBackend for EmptyFiles {
    fn create_directory(
        &self,
        _: &std::path::Path,
    ) -> Result<(), protocol_types::document::DocumentError> {
        Err(protocol_types::document::DocumentError::io("Unsupported"))
    }
    fn list_children(&self, _directory: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }
}

#[test]
fn dispatches_granted_session_and_disconnects_runtime() {
    let root = tempfile::tempdir().unwrap();
    let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
    let state = BackendState::new([WorkspaceRegistration::new(
        workspace_id.clone(),
        "Workspace",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    )])
    .unwrap();
    let handler = BackendRemoteHandler::new(BackendService::start(state).unwrap());
    let grant = SessionGrant::from_authenticated(
        SessionId::try_new("session-1").unwrap(),
        workspace_id.clone(),
        CapabilitySet::default(),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let connected = runtime.block_on(handler.handle(
        grant.clone(),
        request(
            1,
            RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                workspace_id: workspace_id.clone(),
            }),
        ),
    ));
    assert!(matches!(connected.body, ResponseBody::WorkspaceConnect(_)));

    let created = runtime.block_on(handler.handle(
        grant.clone(),
        request(
            4,
            RequestBody::DocumentCreate(DocumentCreateRequest {
                workspace_id: workspace_id.clone(),
                path: WorkspaceRelativePath::parse("new.ts").unwrap(),
                encoding: DocumentEncoding::Utf8,
                content: "const value = 1;".to_owned(),
            }),
        ),
    ));
    assert!(matches!(created.body, ResponseBody::DocumentCreate(_)));
    let mut events = runtime
        .block_on(handler.subscribe(grant.clone()))
        .unwrap()
        .expect("backend handler must expose events");
    let event = runtime
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await
        })
        .unwrap()
        .unwrap();
    assert!(matches!(event.body, EventBody::DocumentReplaced { .. }));

    let snapshot = runtime.block_on(handler.handle(
        grant.clone(),
        request(
            2,
            RequestBody::SnapshotResync(SnapshotRequest {
                workspace_id: workspace_id.clone(),
                reason: SnapshotReason::Reconnect,
            }),
        ),
    ));
    assert!(matches!(snapshot.body, ResponseBody::SnapshotResync(_)));

    handler.disconnect(&grant);
    let disconnected = runtime.block_on(handler.handle(
        grant,
        request(
            3,
            RequestBody::SnapshotResync(SnapshotRequest {
                workspace_id,
                reason: SnapshotReason::Reconnect,
            }),
        ),
    ));
    assert!(matches!(disconnected.body, ResponseBody::Error(_)));
}

#[test]
fn git_extension_events_are_redacted_without_git_read_capability() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let workspace_id = WorkspaceId::try_new("workspace").unwrap();
    let event = EventEnvelope {
        event_sequence: protocol_wire::EventSequence::new(7),
        body: EventBody::ExtensionEvent {
            workspace_id: workspace_id.clone(),
            extension_id: "resolved.git".into(),
            topic: "git.status_changed".into(),
            payload: protocol_wire::ExtensionEventPayload::try_new(
                serde_json::json!({"branch": "secret"}),
            )
            .unwrap(),
        },
    };
    let sink = TokioEventSink {
        sender,
        can_read_git: false,
        can_read_view: true,
        git_extensions: vec!["resolved.git".into()],
    };
    assert!(sink.try_send(event));
    let received = receiver.try_recv().unwrap();
    assert_eq!(received.event_sequence.value(), 7);
    assert!(
        matches!(received.body, EventBody::WorkspaceChanged { workspace_id: id } if id == workspace_id)
    );

    // workspace.git.read を宣言していない id の拡張イベントは伏せない。
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let sink = TokioEventSink {
        sender,
        can_read_git: false,
        can_read_view: true,
        git_extensions: vec!["resolved.git".into()],
    };
    assert!(
        sink.try_send(EventEnvelope {
            event_sequence: protocol_wire::EventSequence::new(8),
            body: EventBody::ExtensionEvent {
                workspace_id: workspace_id.clone(),
                extension_id: "other.git".into(),
                topic: "git.status_changed".into(),
                payload: protocol_wire::ExtensionEventPayload::try_new(
                    serde_json::json!({"branch": "secret"}),
                )
                .unwrap(),
            },
        })
    );
    assert!(matches!(
        receiver.try_recv().unwrap().body,
        EventBody::ExtensionEvent { .. }
    ));

    // workspace.git.read を宣言した package が複数あれば、どの id の git event も伏せる。
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let sink = TokioEventSink {
        sender,
        can_read_git: false,
        can_read_view: true,
        git_extensions: vec!["snowfairy.git".into(), "other.git".into()],
    };
    assert!(
        sink.try_send(EventEnvelope {
            event_sequence: protocol_wire::EventSequence::new(11),
            body: EventBody::ExtensionEvent {
                workspace_id: workspace_id.clone(),
                extension_id: "other.git".into(),
                topic: "git.status_changed".into(),
                payload: protocol_wire::ExtensionEventPayload::try_new(
                    serde_json::json!({"branch": "secret"}),
                )
                .unwrap(),
            },
        })
    );
    assert!(matches!(
        receiver.try_recv().unwrap().body,
        EventBody::WorkspaceChanged { .. }
    ));

    // Git 拡張の id を解決できなかった場合は fail-closed で git.* topic を伏せる。
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let sink = TokioEventSink {
        sender,
        can_read_git: false,
        can_read_view: true,
        git_extensions: Vec::new(),
    };
    assert!(
        sink.try_send(EventEnvelope {
            event_sequence: protocol_wire::EventSequence::new(9),
            body: EventBody::ExtensionEvent {
                workspace_id: workspace_id.clone(),
                extension_id: "renamed.git".into(),
                topic: "git.status_changed".into(),
                payload: protocol_wire::ExtensionEventPayload::try_new(
                    serde_json::json!({"branch": "secret"}),
                )
                .unwrap(),
            },
        })
    );
    let received = receiver.try_recv().unwrap();
    assert_eq!(received.event_sequence.value(), 9);
    assert!(
        matches!(received.body, EventBody::WorkspaceChanged { workspace_id: id } if id == workspace_id),
        "id を解決できなくても git.* は伏せる"
    );

    // git 以外の topic はそのまま届く。
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let sink = TokioEventSink {
        sender,
        can_read_git: false,
        can_read_view: true,
        git_extensions: Vec::new(),
    };
    assert!(
        sink.try_send(EventEnvelope {
            event_sequence: protocol_wire::EventSequence::new(10),
            body: EventBody::ExtensionEvent {
                workspace_id: workspace_id.clone(),
                extension_id: "dev.notes".into(),
                topic: "notes.changed".into(),
                payload: protocol_wire::ExtensionEventPayload::try_new(
                    serde_json::json!({"count": 1}),
                )
                .unwrap(),
            },
        })
    );
    assert!(matches!(
        receiver.try_recv().unwrap().body,
        EventBody::ExtensionEvent { .. }
    ));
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
        git_extensions: Vec::new(),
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
        git_extensions: Vec::new(),
    };
    assert!(passing.try_send(event));
    let received = receiver.try_recv().unwrap();
    let EventBody::WorkspaceViewChanged { view, .. } = received.body else {
        panic!("view event をそのまま配る")
    };
    assert_eq!(view, Some(shared_view()));
}

#[test]
fn view_state_content_reaches_only_sessions_with_workspace_sync() {
    let root = tempfile::tempdir().unwrap();
    let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
    let state = BackendState::new([WorkspaceRegistration::new(
        workspace_id.clone(),
        "Workspace",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    )])
    .unwrap();
    let handler = BackendRemoteHandler::new(BackendService::start(state).unwrap());
    let viewer = session_grant(
        "viewer",
        &workspace_id,
        &[
            protocol_wire::capability::WORKSPACES_CONNECT,
            protocol_wire::capability::WORKSPACE_SYNC,
            protocol_wire::capability::WORKBENCH_WRITE,
        ],
    );
    // 共有を購読できない Session も接続でき、event の連番は同じものを受け取る。
    let blind = session_grant(
        "blind",
        &workspace_id,
        &[protocol_wire::capability::WORKSPACES_CONNECT],
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    for (number, grant) in [(1_u64, viewer.clone()), (2, blind.clone())] {
        let connected = runtime.block_on(handler.handle(
            grant,
            request(
                number,
                RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                    workspace_id: workspace_id.clone(),
                }),
            ),
        ));
        assert!(matches!(connected.body, ResponseBody::WorkspaceConnect(_)));
    }
    let mut viewer_events = runtime
        .block_on(handler.subscribe(viewer.clone()))
        .unwrap()
        .expect("Session へ event を配る");
    let mut blind_events = runtime
        .block_on(handler.subscribe(blind.clone()))
        .unwrap()
        .expect("Session へ event を配る");

    let subscribed = runtime.block_on(handler.handle(
        viewer.clone(),
        request(
            3,
            RequestBody::WorkspaceViewSubscribe(WorkspaceViewSubscribeRequest {
                workspace_id: workspace_id.clone(),
            }),
        ),
    ));
    assert!(matches!(
        subscribed.body,
        ResponseBody::WorkspaceViewSubscribe(_)
    ));

    let mut blind_sequence = None;
    for (number, revision) in [(4_u64, 1_u64), (5, 2)] {
        let updated = runtime.block_on(handler.handle(
            viewer.clone(),
            request(
                number,
                RequestBody::WorkspaceViewUpdate(WorkspaceViewUpdateRequest {
                    workspace_id: workspace_id.clone(),
                    view: shared_view(),
                }),
            ),
        ));
        assert!(matches!(updated.body, ResponseBody::WorkspaceViewUpdate(_)));

        let viewer_event = next_view_event(&runtime, &mut viewer_events);
        let blind_event = next_view_event(&runtime, &mut blind_events);
        assert_eq!(blind_event.event_sequence, viewer_event.event_sequence);
        if let Some(previous) = blind_sequence {
            assert_eq!(blind_event.event_sequence.value(), previous + 1);
        }
        blind_sequence = Some(blind_event.event_sequence.value());

        let EventBody::WorkspaceViewChanged {
            revision: seen,
            view,
            ..
        } = viewer_event.body
        else {
            unreachable!("next_view_event は view event に限定している")
        };
        assert_eq!(seen, revision);
        assert_eq!(
            view.expect("workspace.sync を持つ Session は内容を受け取る")
                .active_path,
            Some(WorkspaceRelativePath::parse("src/secret.rs").unwrap())
        );

        let EventBody::WorkspaceViewChanged {
            revision: seen,
            view,
            ..
        } = blind_event.body
        else {
            unreachable!("next_view_event は view event に限定している")
        };
        assert_eq!(seen, revision);
        assert!(
            view.is_none(),
            "workspace.sync を持たない Session に view の内容を配らない"
        );
    }
    handler.disconnect(&viewer);
    handler.disconnect(&blind);
}

fn session_grant(session: &str, workspace_id: &WorkspaceId, capabilities: &[&str]) -> SessionGrant {
    SessionGrant::from_authenticated(
        SessionId::try_new(session).unwrap(),
        workspace_id.clone(),
        CapabilitySet::try_new(
            capabilities
                .iter()
                .map(|value| CapabilityId::try_new(*value).unwrap()),
        )
        .unwrap(),
    )
}

fn shared_view() -> WorkspaceView {
    WorkspaceView {
        open_documents: vec![WorkspaceDocumentView {
            document_id: None,
            path: Some(WorkspaceRelativePath::parse("src/secret.rs").unwrap()),
            cursor_char: 12,
            selection_start: 0,
            selection_end: 0,
            scroll_x: 0.0,
            scroll_y: 8.0,
        }],
        active_path: Some(WorkspaceRelativePath::parse("src/secret.rs").unwrap()),
        active_document_id: None,
    }
}

fn next_view_event(
    runtime: &tokio::runtime::Runtime,
    events: &mut RemoteEventReceiver,
) -> EventEnvelope {
    let event = runtime
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(1), events.recv())
                .await
                .expect("event が届かない")
        })
        .expect("event receiver が閉じた");
    assert!(
        matches!(event.body, EventBody::WorkspaceViewChanged { .. }),
        "view event だけを配る"
    );
    event
}

fn request(number: u64, body: RequestBody) -> RequestEnvelope {
    RequestEnvelope {
        request_id: RequestId::try_new(format!("request-{number}")).unwrap(),
        body,
    }
}
