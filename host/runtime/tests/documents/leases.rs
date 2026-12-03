use super::support::*;

#[test]
fn workbench_save_finishes_after_client_disconnect_without_blocking_other_requests() {
    use host_runtime::{WorkbenchPersistence, WorkbenchStoreResult};
    use protocol_types::workbench::{ConversationViewState, VersionedViewState};
    use std::sync::{Mutex, mpsc};

    struct BlockingStore {
        entered: mpsc::SyncSender<()>,
        release: Mutex<mpsc::Receiver<()>>,
        state: Mutex<VersionedViewState>,
    }
    impl WorkbenchPersistence for BlockingStore {
        fn load(&self) -> std::io::Result<VersionedViewState> {
            Ok(self.state.lock().unwrap().clone())
        }
        fn compare_and_save(
            &self,
            expected: u64,
            view: ConversationViewState,
        ) -> std::io::Result<WorkbenchStoreResult> {
            self.entered.send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
            let mut state = self.state.lock().unwrap();
            state.update(expected, view).unwrap();
            Ok(WorkbenchStoreResult::Updated(state.clone()))
        }
    }
    let root = tempfile::tempdir().unwrap();
    let workspace_id = WorkspaceId::try_new("workspace-workbench").unwrap();
    let (entered, wait_entered) = mpsc::sync_channel(1);
    let (release, wait_release) = mpsc::sync_channel(1);
    let store = Arc::new(BlockingStore {
        entered,
        release: Mutex::new(wait_release),
        state: Mutex::new(VersionedViewState::default()),
    });
    let service = BackendService::start(BackendState::new([]).unwrap()).unwrap();
    service
        .register_workspace(
            WorkspaceRegistration::new(
                workspace_id.clone(),
                "test",
                root.path().to_owned(),
                Arc::new(TestFiles),
            )
            .with_workbench_persistence(store),
        )
        .unwrap();
    let writer = BackendSession::new(SessionId::try_new("writer").unwrap(), workspace_id.clone());
    let reader = BackendSession::new(SessionId::try_new("reader").unwrap(), workspace_id.clone());
    connect(&service, &writer, workspace_id.clone(), 1);
    connect(&service, &reader, workspace_id.clone(), 2);
    let writer_service = service.clone();
    let writer_session = writer.clone();
    let writer_workspace = workspace_id.clone();
    let pending = std::thread::spawn(move || {
        dispatch(
            &writer_service,
            &writer_session,
            3,
            RequestBody::WorkbenchPut(protocol_wire::WorkbenchPutRequest {
                workspace_id: writer_workspace,
                expected_revision: 0,
                view: serde_json::json!({"show_panel_controls": false}),
            }),
        )
    });
    wait_entered.recv_timeout(Duration::from_secs(2)).unwrap();
    service.disconnect(writer.session_id.clone()).unwrap();
    let initial = dispatch(
        &service,
        &reader,
        4,
        RequestBody::WorkbenchGet(protocol_wire::WorkbenchGetRequest {
            workspace_id: workspace_id.clone(),
        }),
    );
    assert!(matches!(initial, ResponseBody::WorkbenchGet(snapshot) if snapshot.revision == 0));
    release.send(()).unwrap();
    assert!(matches!(
        pending.join().unwrap(),
        ResponseBody::WorkbenchPut(protocol_wire::WorkbenchPutResponse::Updated(_))
    ));
    let after = dispatch(
        &service,
        &reader,
        5,
        RequestBody::WorkbenchGet(protocol_wire::WorkbenchGetRequest { workspace_id }),
    );
    assert!(
        matches!(after, ResponseBody::WorkbenchGet(snapshot) if snapshot.revision == 1 && snapshot.view["show_panel_controls"] == false)
    );
}

#[test]
fn claim_transfers_the_edit_lease_and_keeps_revision_conflict_detection() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("shared.ts");
    fs::write(&path, "base").unwrap();
    let (service, owner, workspace_id) = service(root.path(), "workspace-lease", "session-owner");
    connect(&service, &owner, workspace_id.clone(), 1);
    let other = BackendSession::new(
        SessionId::try_new("session-other").unwrap(),
        workspace_id.clone(),
    );
    connect(&service, &other, workspace_id.clone(), 2);

    let ResponseBody::DocumentOpen(opened) = dispatch(
        &service,
        &owner,
        3,
        RequestBody::DocumentOpen(DocumentOpenRequest {
            workspace_id: workspace_id.clone(),
            path: WorkspaceRelativePath::parse("shared.ts").unwrap(),
        }),
    ) else {
        panic!("expected opened document");
    };
    let document_id = opened.document.document_id.clone();
    assert!(opened.document.owner.is_none());
    assert!(matches!(
        dispatch(
            &service,
            &other,
            4,
            RequestBody::DocumentInspect(protocol_wire::DocumentInspectRequest {
                document_id: document_id.clone(),
            }),
        ),
        ResponseBody::DocumentInspect(_)
    ));

    let events = service.subscribe(owner.clone()).unwrap();
    assert!(matches!(
        dispatch(
            &service,
            &owner,
            5,
            RequestBody::DocumentClaim(DocumentClaimRequest {
                document_id: document_id.clone(),
            }),
        ),
        ResponseBody::DocumentClaim(_)
    ));
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(1)).unwrap().body,
        EventBody::DocumentOwner { document_id: event_id, owner: Some(owner_id) }
            if event_id == document_id && owner_id == owner.session_id
    ));

    let rejected = dispatch(
        &service,
        &other,
        6,
        RequestBody::DocumentEdit(DocumentEditRequest {
            document_id: document_id.clone(),
            base_revision: Revision::new(1),
            transaction: transaction(0, 4, "other"),
        }),
    );
    assert!(
        matches!(rejected, ResponseBody::Error(ref error) if error.code.as_str() == protocol_wire::INVALID_REQUEST)
    );

    assert!(matches!(
        dispatch(
            &service,
            &other,
            7,
            RequestBody::DocumentClaim(DocumentClaimRequest {
                document_id: document_id.clone(),
            }),
        ),
        ResponseBody::DocumentClaim(_)
    ));
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(1)).unwrap().body,
        EventBody::DocumentOwner { document_id: event_id, owner: Some(owner_id) }
            if event_id == document_id && owner_id == other.session_id
    ));
    assert!(matches!(
        dispatch(
            &service,
            &owner,
            8,
            RequestBody::DocumentEdit(DocumentEditRequest {
                document_id: document_id.clone(),
                base_revision: Revision::new(1),
                transaction: transaction(0, 4, "owner"),
            }),
        ),
        ResponseBody::Error(_)
    ));

    assert!(matches!(
        dispatch(
            &service,
            &other,
            9,
            RequestBody::DocumentEdit(DocumentEditRequest {
                document_id: document_id.clone(),
                base_revision: Revision::new(1),
                transaction: transaction(0, 4, "other"),
            }),
        ),
        ResponseBody::DocumentEdit(_)
    ));
    // 編集権を持っていても古い revision は受理しない。
    assert!(matches!(
        dispatch(
            &service,
            &other,
            10,
            RequestBody::DocumentEdit(DocumentEditRequest {
                document_id,
                base_revision: Revision::new(1),
                transaction: transaction(0, 5, "stale"),
            }),
        ),
        ResponseBody::Error(error) if error.code.as_str() == REVISION_CONFLICT
    ));
}

#[test]
fn disconnect_releases_document_ownership_for_other_sessions() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("shared.ts");
    fs::write(&path, "base").unwrap();
    let (service, owner, workspace_id) =
        service(root.path(), "workspace-disconnect", "session-owner");
    connect(&service, &owner, workspace_id.clone(), 1);
    let other = BackendSession::new(
        SessionId::try_new("session-other").unwrap(),
        workspace_id.clone(),
    );
    connect(&service, &other, workspace_id.clone(), 2);

    let ResponseBody::DocumentOpen(opened) = dispatch(
        &service,
        &owner,
        3,
        RequestBody::DocumentOpen(DocumentOpenRequest {
            workspace_id: workspace_id.clone(),
            path: WorkspaceRelativePath::parse("shared.ts").unwrap(),
        }),
    ) else {
        panic!("expected opened document");
    };
    let document_id = opened.document.document_id.clone();
    dispatch(
        &service,
        &other,
        4,
        RequestBody::DocumentInspect(protocol_wire::DocumentInspectRequest {
            document_id: document_id.clone(),
        }),
    );
    let events = service.subscribe(other.clone()).unwrap();
    assert!(matches!(
        dispatch(
            &service,
            &owner,
            5,
            RequestBody::DocumentClaim(DocumentClaimRequest {
                document_id: document_id.clone(),
            }),
        ),
        ResponseBody::DocumentClaim(_)
    ));
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(1)).unwrap().body,
        EventBody::DocumentOwner { owner: Some(_), .. }
    ));

    service.disconnect(owner.session_id.clone()).unwrap();
    assert!(matches!(
        events.recv_timeout(Duration::from_secs(1)).unwrap().body,
        EventBody::DocumentOwner { document_id: event_id, owner: None }
            if event_id == document_id
    ));

    assert!(matches!(
        dispatch(
            &service,
            &other,
            6,
            RequestBody::DocumentEdit(DocumentEditRequest {
                document_id,
                base_revision: Revision::new(1),
                transaction: transaction(0, 4, "after-disconnect"),
            }),
        ),
        ResponseBody::DocumentEdit(_)
    ));
}

#[test]
fn idle_document_owner_is_released_and_notified() {
    let root = tempfile::tempdir().unwrap();
    let (service, session, workspace_id) = service_with_timeout(
        root.path(),
        "workspace-idle",
        "session-idle",
        Some(Duration::ZERO),
    );
    connect(&service, &session, workspace_id.clone(), 1);
    let ResponseBody::DocumentCreate(created) = dispatch(
        &service,
        &session,
        2,
        RequestBody::DocumentCreate(DocumentCreateRequest {
            workspace_id,
            path: WorkspaceRelativePath::parse("idle.ts").unwrap(),
            encoding: DocumentEncoding::Utf8,
            content: String::new(),
        }),
    ) else {
        panic!("expected created document");
    };
    let document_id = created.document.document_id.clone();
    let events = service.subscribe(session.clone()).unwrap();
    assert!(matches!(
        dispatch(
            &service,
            &session,
            3,
            RequestBody::DocumentClaim(DocumentClaimRequest {
                document_id: document_id.clone(),
            }),
        ),
        ResponseBody::DocumentClaim(_)
    ));
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let event = events.recv_timeout(Duration::from_millis(100)).unwrap();
        if matches!(
            event.body,
            EventBody::DocumentOwner { document_id: event_id, owner: None }
                if event_id == document_id
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "idle release was not notified"
        );
    }
    let ResponseBody::DocumentInspect(snapshot) = dispatch(
        &service,
        &session,
        4,
        RequestBody::DocumentInspect(protocol_wire::DocumentInspectRequest { document_id }),
    ) else {
        panic!("expected inspected document");
    };
    assert!(snapshot.document.owner.is_none());
}

fn transaction(start: u64, end: u64, replacement: &str) -> DocumentTransaction {
    DocumentTransaction::try_new(vec![
        DocumentTextEdit::try_new(start, end, replacement).unwrap(),
    ])
    .unwrap()
}

#[test]
fn failed_workbench_save_does_not_advance_the_host_state() {
    use host_runtime::{WorkbenchPersistence, WorkbenchStoreResult};
    use protocol_types::workbench::{ConversationViewState, VersionedViewState};
    struct FailingStore;
    impl WorkbenchPersistence for FailingStore {
        fn load(&self) -> std::io::Result<VersionedViewState> {
            Ok(VersionedViewState::default())
        }
        fn compare_and_save(
            &self,
            _: u64,
            _: ConversationViewState,
        ) -> std::io::Result<WorkbenchStoreResult> {
            Err(std::io::Error::other("disk failure"))
        }
    }
    let root = tempfile::tempdir().unwrap();
    let workspace = WorkspaceId::try_new("workspace-failed-save").unwrap();
    let service = BackendService::start(BackendState::new([]).unwrap()).unwrap();
    service
        .register_workspace(
            WorkspaceRegistration::new(
                workspace.clone(),
                "test",
                root.path().to_owned(),
                Arc::new(TestFiles),
            )
            .with_workbench_persistence(Arc::new(FailingStore)),
        )
        .unwrap();
    let session = BackendSession::new(SessionId::try_new("writer").unwrap(), workspace.clone());
    connect(&service, &session, workspace.clone(), 1);
    let event_receiver = service.subscribe(session.clone()).unwrap();
    let result = service.dispatch(
        session.clone(),
        RequestEnvelope {
            request_id: RequestId::try_new("write-failure").unwrap(),
            body: RequestBody::WorkbenchPut(protocol_wire::WorkbenchPutRequest {
                workspace_id: workspace.clone(),
                expected_revision: 0,
                view: serde_json::json!({"show_panel_controls": false}),
            }),
        },
    );
    assert!(result.is_err());
    assert!(event_receiver.try_recv().is_err());
    let current = dispatch(
        &service,
        &session,
        2,
        RequestBody::WorkbenchGet(protocol_wire::WorkbenchGetRequest {
            workspace_id: workspace,
        }),
    );
    assert!(
        matches!(current, ResponseBody::WorkbenchGet(snapshot) if snapshot.revision == 0 && snapshot.view.is_null())
    );
}
