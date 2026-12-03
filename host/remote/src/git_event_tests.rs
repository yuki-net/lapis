//! Git 拡張イベントが capability 付き Session へ素通しすることを確かめる。

use std::{path::Path, sync::Arc};

use host_runtime::{
    BackendService, BackendState, WorkspaceEntry, WorkspaceFileBackend, WorkspaceRegistration,
};
use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_wire::{
    CapabilityId, CapabilitySet, EventBody, RequestBody, RequestEnvelope, RequestId, ResponseBody,
    SessionId, WorkspaceConnectRequest, WorkspaceId,
};

use crate::{BackendRemoteHandler, RemoteRequestHandler, SessionGrant};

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
    fn create_directory(&self, _: &std::path::Path) -> Result<(), DocumentError> {
        Err(DocumentError::io("Unsupported"))
    }

    fn list_children(&self, _directory: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }
}

#[test]
fn git_extension_events_reach_sessions_with_git_read_capability() {
    let root = tempfile::tempdir().unwrap();
    let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
    let mut state = BackendState::new([WorkspaceRegistration::new(
        workspace_id.clone(),
        "Workspace",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    )])
    .unwrap();
    state.set_extension_publishers(["snowfairy.git"]);
    let service = BackendService::start(state).unwrap();
    let handler = BackendRemoteHandler::new(service.clone());
    let reader = SessionGrant::from_authenticated(
        SessionId::try_new("reader").unwrap(),
        workspace_id.clone(),
        CapabilitySet::try_new([
            CapabilityId::try_new(protocol_wire::capability::WORKSPACES_CONNECT).unwrap(),
            CapabilityId::try_new("workspace.git.read").unwrap(),
        ])
        .unwrap(),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    let connected = runtime.block_on(handler.handle(
        reader.clone(),
        RequestEnvelope {
            request_id: RequestId::try_new("request-1").unwrap(),
            body: RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                workspace_id: workspace_id.clone(),
            }),
        },
    ));
    assert!(matches!(connected.body, ResponseBody::WorkspaceConnect(_)));
    let mut events = runtime
        .block_on(handler.subscribe(reader.clone()))
        .unwrap()
        .expect("Session へ event を配る");

    service
        .publish_extension_event(
            workspace_id.clone(),
            "snowfairy.git".to_owned(),
            "git.status_changed".to_owned(),
            protocol_wire::ExtensionEventPayload::try_new(serde_json::json!({
                "repository_id": "root",
                "status": {"branch": "main"},
            }))
            .unwrap(),
        )
        .unwrap();

    let event = runtime
        .block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(1), events.recv()).await
        })
        .unwrap()
        .unwrap();
    let EventBody::ExtensionEvent {
        workspace_id: id,
        extension_id,
        topic,
        ..
    } = event.body
    else {
        panic!("workspace.git.read を持つ Session には内容をそのまま配る");
    };
    assert_eq!(id, workspace_id);
    assert_eq!(extension_id, "snowfairy.git");
    assert_eq!(topic, "git.status_changed");
    handler.disconnect(&reader);
}
