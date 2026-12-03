//! 拡張イベントの配信と拡張向け Workspace 監視通知の Host 側挙動。

use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use host_runtime::{
    BackendEventReceiver, BackendService, BackendSession, BackendState, WorkspaceEntry,
    WorkspaceFileBackend, WorkspaceRegistration,
};
use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_wire::{
    CreateDirectoryRequest, EventBody, ExtensionEventPayload, FORBIDDEN, HostExtensionEventRequest,
    INVALID_REQUEST, NOT_FOUND, RequestBody, RequestEnvelope, RequestId, ResponseBody, SessionId,
    WorkspaceConnectRequest, WorkspaceId, WorkspaceRelativePath,
};

/// 監視通知を出せる file backend。create_directory は成功させ、changes は test 側が握る。
struct WatchFiles {
    changes: Mutex<Option<mpsc::Receiver<()>>>,
}

impl WatchFiles {
    fn pair() -> (Arc<Self>, mpsc::SyncSender<()>) {
        let (sender, receiver) = mpsc::sync_channel(16);
        (
            Arc::new(Self {
                changes: Mutex::new(Some(receiver)),
            }),
            sender,
        )
    }
}

impl DocumentRepository for WatchFiles {
    fn read_file(&self, _path: &Path) -> Result<FileData, DocumentError> {
        Err(DocumentError::io("not used by this test"))
    }

    fn write_file(
        &self,
        _path: &Path,
        _content: &[u8],
        _expected: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        Err(DocumentError::io("not used by this test"))
    }

    fn fingerprint(&self, _path: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(None)
    }
}

impl WorkspaceFileBackend for WatchFiles {
    fn create_directory(&self, _directory: &Path) -> Result<(), DocumentError> {
        Ok(())
    }

    fn list_children(&self, _directory: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }

    fn changes(&self) -> Option<mpsc::Receiver<()>> {
        self.changes.lock().unwrap().take()
    }
}

struct Fixture {
    service: BackendService,
    _root: tempfile::TempDir,
}

fn service_with_workspaces(
    publishers: &[&str],
    workspace_ids: &[&str],
) -> (Fixture, Vec<(WorkspaceId, mpsc::SyncSender<()>)>) {
    let root = tempfile::tempdir().unwrap();
    let mut registrations = Vec::new();
    let mut watchers = Vec::new();
    for id in workspace_ids {
        let workspace_id = WorkspaceId::try_new(*id).unwrap();
        let workspace_root = root.path().join(id);
        std::fs::create_dir(&workspace_root).unwrap();
        let (files, sender) = WatchFiles::pair();
        registrations.push(WorkspaceRegistration::new(
            workspace_id.clone(),
            *id,
            workspace_root,
            files,
        ));
        watchers.push((workspace_id, sender));
    }
    let state = BackendState::new(registrations)
        .unwrap()
        .with_extension_publishers(publishers.iter().map(|id| id.to_string()));
    (
        Fixture {
            service: BackendService::start(state).unwrap(),
            _root: root,
        },
        watchers,
    )
}

fn session(name: &str, workspace_id: &WorkspaceId) -> BackendSession {
    BackendSession::new(SessionId::try_new(name).unwrap(), workspace_id.clone())
}

fn envelope(request_id: &str, body: RequestBody) -> RequestEnvelope {
    RequestEnvelope {
        request_id: RequestId::try_new(request_id).unwrap(),
        body,
    }
}

fn connect(service: &BackendService, session: &BackendSession) {
    let response = service
        .dispatch(
            session.clone(),
            envelope(
                "connect",
                RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                    workspace_id: session.workspace_id.clone(),
                }),
            ),
        )
        .unwrap();
    assert!(matches!(response.body, ResponseBody::WorkspaceConnect(_)));
}

fn publish(
    service: &BackendService,
    session: &BackendSession,
    extension_id: &str,
    topic: &str,
) -> ResponseBody {
    service
        .dispatch(
            session.clone(),
            envelope(
                "publish",
                RequestBody::HostExtensionEvent(HostExtensionEventRequest {
                    workspace_id: session.workspace_id.clone(),
                    extension_id: extension_id.to_owned(),
                    topic: topic.to_owned(),
                    payload: ExtensionEventPayload::try_new(serde_json::json!({"branch": "main"}))
                        .unwrap(),
                }),
            ),
        )
        .unwrap()
        .body
}

fn next_event(receiver: &BackendEventReceiver) -> EventBody {
    receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("event が届く")
        .body
}

fn assert_no_event(receiver: &BackendEventReceiver) {
    match receiver.recv_timeout(Duration::from_millis(300)) {
        Err(mpsc::RecvTimeoutError::Timeout) | Err(mpsc::RecvTimeoutError::Disconnected) => {}
        other => panic!("event が届かないはず: {other:?}"),
    }
}

#[test]
fn extension_event_is_broadcast_only_to_subscribed_sessions_of_the_workspace() {
    let first = WorkspaceId::try_new("workspace-1").unwrap();
    let second = WorkspaceId::try_new("workspace-2").unwrap();
    let (fixture, _watchers) =
        service_with_workspaces(&["dev.example.git"], &["workspace-1", "workspace-2"]);
    let service = &fixture.service;
    let in_workspace = session("session-in", &first);
    let other_workspace = session("session-other", &second);
    for target in [&in_workspace, &other_workspace] {
        connect(service, target);
    }
    let subscribed = service.subscribe(in_workspace.clone()).unwrap();
    let other = service.subscribe(other_workspace.clone()).unwrap();

    let response = publish(service, &in_workspace, "dev.example.git", "status.changed");
    let ResponseBody::HostExtensionEvent(response) = response else {
        panic!("unexpected response: {response:?}")
    };
    assert_eq!(response.extension_id, "dev.example.git");
    assert_eq!(response.topic, "status.changed");

    let body = next_event(&subscribed);
    let EventBody::ExtensionEvent {
        extension_id,
        topic,
        payload,
        ..
    } = body
    else {
        panic!("extension.event が届くはず: {body:?}")
    };
    assert_eq!(extension_id, "dev.example.git");
    assert_eq!(topic, "status.changed");
    assert_eq!(payload.as_value(), &serde_json::json!({"branch": "main"}));

    assert_no_event(&other);
}

#[test]
fn extension_event_publish_rejects_unknown_extension_topic_and_unconnected_session() {
    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let (fixture, _watchers) = service_with_workspaces(&["dev.example.git"], &["workspace-1"]);
    let service = &fixture.service;
    let connected = session("session-connected", &workspace);
    connect(service, &connected);
    let _subscribed = service.subscribe(connected.clone()).unwrap();

    // 未登録の extension_id は NOT_FOUND。
    let response = publish(service, &connected, "dev.example.unknown", "status.changed");
    let ResponseBody::Error(error) = response else {
        panic!("error が返るはず: {response:?}")
    };
    assert_eq!(error.code.as_str(), NOT_FOUND);

    // 空 topic は INVALID_REQUEST。
    let response = publish(service, &connected, "dev.example.git", "");
    let ResponseBody::Error(error) = response else {
        panic!("error が返るはず: {response:?}")
    };
    assert_eq!(error.code.as_str(), INVALID_REQUEST);

    // 接続していない Session からの発行は拒否され、event は発行されない。
    let stranger = session("session-stranger", &workspace);
    let response = publish(service, &stranger, "dev.example.git", "status.changed");
    assert!(matches!(response, ResponseBody::Error(_)));

    // 別 Workspace を指す要求は拒否される。
    let other = WorkspaceId::try_new("workspace-2").unwrap();
    let response = service
        .dispatch(
            connected.clone(),
            envelope(
                "cross",
                RequestBody::HostExtensionEvent(HostExtensionEventRequest {
                    workspace_id: other,
                    extension_id: "dev.example.git".into(),
                    topic: "status.changed".into(),
                    payload: ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
                }),
            ),
        )
        .unwrap()
        .body;
    let ResponseBody::Error(error) = response else {
        panic!("error が返るはず: {response:?}")
    };
    assert_eq!(error.code.as_str(), FORBIDDEN);
}

#[test]
fn service_level_publish_extension_event_reaches_subscribed_sessions() {
    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let (fixture, _watchers) = service_with_workspaces(&["dev.example.git"], &["workspace-1"]);
    let service = &fixture.service;
    let connected = session("session-connected", &workspace);
    connect(service, &connected);
    let receiver = service.subscribe(connected.clone()).unwrap();

    // 拡張プロセスからの経路（broker 呼び出しから host が転送する先）。
    let sequence = service
        .publish_extension_event(
            workspace.clone(),
            "dev.example.git",
            "status.changed",
            ExtensionEventPayload::try_new(serde_json::json!({"dirty": true})).unwrap(),
        )
        .unwrap();
    assert_eq!(sequence.value(), 1);

    let body = next_event(&receiver);
    assert!(matches!(
        body,
        EventBody::ExtensionEvent { ref extension_id, ref topic, .. }
            if extension_id == "dev.example.git" && topic == "status.changed"
    ));

    // 未登録の拡張は service 経由でも拒否される。
    assert!(
        service
            .publish_extension_event(
                workspace.clone(),
                "dev.example.unknown",
                "status.changed",
                ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
            )
            .is_err()
    );
}

#[test]
fn watch_subscribe_sends_initial_burst_and_forwards_workspace_notifications() {
    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let (fixture, mut watchers) =
        service_with_workspaces(&["dev.example.git"], &["workspace-1", "workspace-2"]);
    let service = &fixture.service;
    let (_, files) = watchers.remove(0);
    let (_, other_files) = watchers.remove(0);
    let actor = session("session-actor", &workspace);
    connect(service, &actor);
    let _session_events = service.subscribe(actor.clone()).unwrap();

    let watch = service
        .subscribe_extension_watch("dev.example.git", workspace.clone())
        .unwrap();

    // 購読直後に snapshot 的な初期 burst が届く。
    assert!(matches!(
        next_event(&watch),
        EventBody::WorkspaceChanged { ref workspace_id } if workspace_id == &workspace
    ));
    assert!(matches!(
        next_event(&watch),
        EventBody::FilesChanged { ref workspace_id } if workspace_id == &workspace
    ));

    // 外部ファイル変更は既存の files.changed としてそのまま転送される。
    files.send(()).unwrap();
    assert!(matches!(
        next_event(&watch),
        EventBody::FilesChanged { ref workspace_id } if workspace_id == &workspace
    ));

    // Workspace 操作による workspace.changed も転送される。
    let response = service
        .dispatch(
            actor.clone(),
            envelope(
                "mkdir",
                RequestBody::CreateDirectory(CreateDirectoryRequest {
                    workspace_id: workspace.clone(),
                    path: WorkspaceRelativePath::parse("new-dir").unwrap(),
                }),
            ),
        )
        .unwrap();
    assert!(matches!(response.body, ResponseBody::CreateDirectory(_)));
    assert!(matches!(
        next_event(&watch),
        EventBody::WorkspaceChanged { ref workspace_id } if workspace_id == &workspace
    ));

    // 購読していない別 Workspace の変化は転送されない。
    other_files.send(()).unwrap();
    assert_no_event(&watch);
}

#[test]
fn watch_unsubscribe_stops_forwarding_and_resubscribe_replays_the_burst() {
    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let (fixture, mut watchers) = service_with_workspaces(&["dev.example.git"], &["workspace-1"]);
    let service = &fixture.service;
    let (_, files) = watchers.remove(0);

    let watch = service
        .subscribe_extension_watch("dev.example.git", workspace.clone())
        .unwrap();
    assert!(matches!(
        next_event(&watch),
        EventBody::WorkspaceChanged { .. }
    ));
    assert!(matches!(next_event(&watch), EventBody::FilesChanged { .. }));

    service
        .unsubscribe_extension_watch("dev.example.git")
        .unwrap();
    files.send(()).unwrap();
    assert_no_event(&watch);

    // 拡張プロセスの再起動後の再購読では、同じ初期 burst で再同期する。
    let resubscribed = service
        .subscribe_extension_watch("dev.example.git", workspace.clone())
        .unwrap();
    assert!(matches!(
        next_event(&resubscribed),
        EventBody::WorkspaceChanged { ref workspace_id } if workspace_id == &workspace
    ));
    assert!(matches!(
        next_event(&resubscribed),
        EventBody::FilesChanged { ref workspace_id } if workspace_id == &workspace
    ));
    files.send(()).unwrap();
    assert!(matches!(
        next_event(&resubscribed),
        EventBody::FilesChanged { .. }
    ));

    // 解除は冪等。
    service
        .unsubscribe_extension_watch("dev.example.git")
        .unwrap();
    service
        .unsubscribe_extension_watch("dev.example.git")
        .unwrap();
}

#[test]
fn watch_subscribe_rejects_unknown_extension_and_workspace() {
    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let (fixture, _watchers) = service_with_workspaces(&["dev.example.git"], &["workspace-1"]);
    let service = &fixture.service;

    assert!(
        service
            .subscribe_extension_watch("dev.example.unknown", workspace.clone())
            .is_err()
    );
    assert!(
        service
            .subscribe_extension_watch(
                "dev.example.git",
                WorkspaceId::try_new("workspace-missing").unwrap()
            )
            .is_err()
    );
}
