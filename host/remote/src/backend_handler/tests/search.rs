use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

use crate::{BackendRemoteHandler, RemoteRequestHandler, SessionGrant};
use host_runtime::{BackendService, BackendState, WorkspaceRegistration};
use protocol_types::workspace::{SearchError, SearchHit, WorkspaceSearchBackend};
use protocol_wire::{CapabilitySet, ResponseBody, SessionId, WorkspaceConnectRequest, WorkspaceId};

use super::{EmptyFiles, request};

struct FixedSearch;

impl WorkspaceSearchBackend for FixedSearch {
    fn search(&self, _: &Path, _: &str, _: &AtomicBool) -> Result<Vec<SearchHit>, SearchError> {
        Ok(vec![SearchHit {
            path: "src/main.rs".into(),
            line: 1,
            utf8_column: 1,
            preview: "needle".to_owned(),
        }])
    }
}

#[test]
fn workspace_search_reaches_the_runtime_and_returns_hits() {
    let root = tempfile::tempdir().unwrap();
    let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
    let state = BackendState::new([WorkspaceRegistration::new(
        workspace_id.clone(),
        "Workspace",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    )
    .with_search(Arc::new(FixedSearch))])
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
            protocol_wire::RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                workspace_id: workspace_id.clone(),
            }),
        ),
    ));
    assert!(matches!(connected.body, ResponseBody::WorkspaceConnect(_)));

    let searched = runtime.block_on(handler.handle(
        grant,
        request(
            2,
            protocol_wire::RequestBody::WorkspaceSearch(protocol_wire::WorkspaceSearchRequest {
                workspace_id,
                query: "needle".to_owned(),
            }),
        ),
    ));
    let ResponseBody::WorkspaceSearch(search) = searched.body else {
        panic!("search response required");
    };
    assert_eq!(search.hits.len(), 1);
    assert_eq!(search.hits[0].path.as_str(), "src/main.rs");
}
