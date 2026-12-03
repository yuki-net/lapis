use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use runtime::{
    BackendService, BackendSession, BackendState, WorkspaceFileBackend, WorkspaceRegistration,
};
use types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use types::workspace::{SearchError, SearchHit, WorkspaceSearchBackend};
use wire::{
    RequestBody, RequestEnvelope, RequestId, ResponseBody, SessionId, WorkspaceConnectRequest,
    WorkspaceSearchRequest,
};

struct EmptyFiles;

impl DocumentRepository for EmptyFiles {
    fn read_file(&self, _: &Path) -> Result<FileData, DocumentError> {
        Err(DocumentError::io("files are not used"))
    }

    fn write_file(
        &self,
        _: &Path,
        _: &[u8],
        _: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        Err(DocumentError::io("files are not used"))
    }

    fn fingerprint(&self, _: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(None)
    }
}

impl WorkspaceFileBackend for EmptyFiles {
    fn create_directory(&self, _: &Path) -> Result<(), DocumentError> {
        Err(DocumentError::io("files are not used"))
    }

    fn list_children(&self, _: &Path) -> Result<Vec<runtime::WorkspaceEntry>, DocumentError> {
        Ok(Vec::new())
    }
}

struct FixedSearch;

impl WorkspaceSearchBackend for FixedSearch {
    fn search(&self, _: &Path, query: &str, _: &AtomicBool) -> Result<Vec<SearchHit>, SearchError> {
        if query != "needle" {
            return Ok(Vec::new());
        }
        Ok(vec![SearchHit {
            path: PathBuf::from("src/main.rs"),
            line: 2,
            utf8_column: 3,
            preview: "needle".to_owned(),
        }])
    }
}

fn service(with_search: bool) -> (BackendService, BackendSession) {
    let root = tempfile::tempdir().unwrap();
    let workspace_id = wire::WorkspaceId::try_new("workspace-1").unwrap();
    let mut registration = WorkspaceRegistration::new(
        workspace_id.clone(),
        "Workspace",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    );
    if with_search {
        registration = registration.with_search(Arc::new(FixedSearch));
    }
    let state = BackendState::new([registration]).unwrap();
    let service = BackendService::start(state).unwrap();
    let session = BackendSession::new(SessionId::try_new("session-1").unwrap(), workspace_id);
    (service, session)
}

fn dispatch(
    service: &BackendService,
    session: &BackendSession,
    request: u64,
    body: RequestBody,
) -> ResponseBody {
    service
        .dispatch(
            session.clone(),
            RequestEnvelope {
                request_id: RequestId::try_new(format!("request-{request}")).unwrap(),
                body,
            },
        )
        .unwrap()
        .body
}

#[test]
fn search_returns_host_hits_in_workspace_relative_paths() {
    let (service, session) = service(true);
    let workspace_id = session.workspace_id.clone();
    assert!(matches!(
        dispatch(
            &service,
            &session,
            1,
            RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
                workspace_id: workspace_id.clone(),
            }),
        ),
        ResponseBody::WorkspaceConnect(_)
    ));

    let body = dispatch(
        &service,
        &session,
        2,
        RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id,
            query: "needle".to_owned(),
        }),
    );

    let ResponseBody::WorkspaceSearch(response) = body else {
        panic!("search response required");
    };
    assert_eq!(response.hits.len(), 1);
    assert_eq!(response.hits[0].path.as_str(), "src/main.rs");
    assert_eq!(response.hits[0].line, 2);
    assert_eq!(response.hits[0].utf8_column, 3);
}

#[test]
fn search_rejects_another_workspace_and_unconnected_sessions() {
    let (service, session) = service(true);
    let other = wire::WorkspaceId::try_new("workspace-2").unwrap();
    let body = dispatch(
        &service,
        &session,
        1,
        RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id: other,
            query: "needle".to_owned(),
        }),
    );
    assert!(matches!(
        body,
        ResponseBody::Error(ref error) if error.code.as_str() == wire::FORBIDDEN
    ));

    let body = dispatch(
        &service,
        &session,
        2,
        RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id: session.workspace_id.clone(),
            query: "needle".to_owned(),
        }),
    );
    assert!(matches!(
        body,
        ResponseBody::Error(ref error) if error.code.as_str() == wire::INVALID_REQUEST
    ));
}

#[test]
fn host_without_a_search_backend_reports_unsupported() {
    let (service, session) = service(false);
    let workspace_id = session.workspace_id.clone();
    dispatch(
        &service,
        &session,
        1,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: workspace_id.clone(),
        }),
    );

    let body = dispatch(
        &service,
        &session,
        2,
        RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id,
            query: "needle".to_owned(),
        }),
    );
    assert!(matches!(
        body,
        ResponseBody::Error(ref error) if error.code.as_str() == wire::UNSUPPORTED
    ));
}

#[test]
fn oversized_query_is_rejected_before_searching() {
    let (service, session) = service(true);
    let workspace_id = session.workspace_id.clone();
    dispatch(
        &service,
        &session,
        1,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: workspace_id.clone(),
        }),
    );

    let body = dispatch(
        &service,
        &session,
        2,
        RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id,
            query: "x".repeat(4_097),
        }),
    );
    assert!(matches!(
        body,
        ResponseBody::Error(ref error) if error.code.as_str() == wire::INVALID_REQUEST
    ));
}
