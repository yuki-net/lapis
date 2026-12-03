use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use host_runtime::{
    BackendService, BackendSession, BackendState, WorkspaceFileBackend, WorkspaceRegistration,
};
use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_types::workspace::{SearchError, SearchHit, WorkspaceSearchBackend};
use protocol_wire::{
    RequestBody, RequestEnvelope, RequestId, ResponseBody, SessionId, WorkbenchGetRequest,
    WorkspaceConnectRequest, WorkspaceSearchRequest,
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

    fn list_children(&self, _: &Path) -> Result<Vec<host_runtime::WorkspaceEntry>, DocumentError> {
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
    let search: Option<Arc<dyn WorkspaceSearchBackend>> =
        with_search.then(|| Arc::new(FixedSearch) as Arc<dyn WorkspaceSearchBackend>);
    service_with_search(search)
}

fn service_with_search(
    search: Option<Arc<dyn WorkspaceSearchBackend>>,
) -> (BackendService, BackendSession) {
    let root = tempfile::tempdir().unwrap();
    let workspace_id = protocol_wire::WorkspaceId::try_new("workspace-1").unwrap();
    let mut registration = WorkspaceRegistration::new(
        workspace_id.clone(),
        "Workspace",
        root.path().to_owned(),
        Arc::new(EmptyFiles),
    );
    if let Some(search) = search {
        registration = registration.with_search(search);
    }
    let state = BackendState::new([registration]).unwrap();
    let service = BackendService::start(state).unwrap();
    let session = BackendSession::new(SessionId::try_new("session-1").unwrap(), workspace_id);
    (service, session)
}

struct BlockingSearch {
    started: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
}

impl WorkspaceSearchBackend for BlockingSearch {
    fn search(
        &self,
        _: &Path,
        _: &str,
        cancelled: &AtomicBool,
    ) -> Result<Vec<SearchHit>, SearchError> {
        let _ = self.started.send(());
        let release = self.release.lock().unwrap();
        loop {
            if cancelled.load(Ordering::Relaxed) {
                break;
            }
            match release.recv_timeout(Duration::from_millis(10)) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        Ok(Vec::new())
    }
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
    let other = protocol_wire::WorkspaceId::try_new("workspace-2").unwrap();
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
        ResponseBody::Error(ref error) if error.code.as_str() == protocol_wire::FORBIDDEN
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
        ResponseBody::Error(ref error) if error.code.as_str() == protocol_wire::INVALID_REQUEST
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
        ResponseBody::Error(ref error) if error.code.as_str() == protocol_wire::UNSUPPORTED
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
        ResponseBody::Error(ref error) if error.code.as_str() == protocol_wire::INVALID_REQUEST
    ));
}

#[test]
fn other_requests_complete_while_a_search_runs() {
    let (started, started_rx) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let (service, session) = service_with_search(Some(Arc::new(BlockingSearch {
        started,
        release: Mutex::new(release_rx),
    })));
    let workspace_id = session.workspace_id.clone();
    dispatch(
        &service,
        &session,
        1,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: workspace_id.clone(),
        }),
    );

    let search_service = service.clone();
    let search_session = session.clone();
    let search_workspace = workspace_id.clone();
    let search = thread::spawn(move || {
        dispatch(
            &search_service,
            &search_session,
            2,
            RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
                workspace_id: search_workspace,
                query: "needle".to_owned(),
            }),
        )
    });
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("search must start");

    let (other_done, other_rx) = mpsc::channel();
    let other_service = service.clone();
    let other_session = session.clone();
    let other_workspace = workspace_id.clone();
    let other = thread::spawn(move || {
        let body = dispatch(
            &other_service,
            &other_session,
            3,
            RequestBody::WorkbenchGet(WorkbenchGetRequest {
                workspace_id: other_workspace,
            }),
        );
        let _ = other_done.send(body);
    });
    let other_result = other_rx.recv_timeout(Duration::from_secs(2));

    release.send(()).unwrap();
    let search_result = search.join().unwrap();
    other.join().unwrap();

    assert!(
        matches!(other_result, Ok(ResponseBody::WorkbenchGet(_))),
        "another request must complete while the search is in flight"
    );
    assert!(matches!(search_result, ResponseBody::WorkspaceSearch(_)));
}

#[test]
fn disconnect_cancels_an_in_flight_search() {
    let (started, started_rx) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let (service, session) = service_with_search(Some(Arc::new(BlockingSearch {
        started,
        release: Mutex::new(release_rx),
    })));
    let workspace_id = session.workspace_id.clone();
    dispatch(
        &service,
        &session,
        1,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: workspace_id.clone(),
        }),
    );

    let search_service = service.clone();
    let search_session = session.clone();
    let search = thread::spawn(move || {
        dispatch(
            &search_service,
            &search_session,
            2,
            RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
                workspace_id,
                query: "needle".to_owned(),
            }),
        )
    });
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("search must start");

    service.disconnect(session.session_id.clone()).unwrap();
    let (done, done_rx) = mpsc::channel();
    let waiter = thread::spawn(move || {
        let _ = done.send(search.join().unwrap());
    });
    let result = done_rx.recv_timeout(Duration::from_secs(2));
    let _ = release.send(());
    waiter.join().unwrap();

    assert!(
        result.is_ok(),
        "disconnect must cancel the in-flight search without waiting for release"
    );
    assert!(matches!(result.unwrap(), ResponseBody::WorkspaceSearch(_)));
}
