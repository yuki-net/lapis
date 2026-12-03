use host_app::BackendHost;
use protocol_wire::{
    DocumentEditRequest, DocumentOpenRequest, DocumentTextEdit, DocumentTransaction, EventBody,
    RequestBody, ResponseBody, WorkspaceRelativePath,
};

#[test]
fn registering_the_same_workspace_reuses_its_runtime_identity() {
    let root = tempfile::tempdir().unwrap();
    let host = BackendHost::start().unwrap();
    let first = host.register_workspace(root.path()).unwrap();
    let second = host.register_workspace(&root.path().join(".")).unwrap();
    assert_eq!(first, second);
}

#[test]
fn embedded_clients_share_document_revisions_and_reconnect_state() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("note.txt"), "initial").unwrap();
    let host = BackendHost::start().unwrap();
    let first = host.connect(root.path()).unwrap();
    let second = host.connect(root.path()).unwrap();
    let open = |client: &host_runtime::EmbeddedClient| {
        let ResponseBody::DocumentOpen(response) = client
            .request(RequestBody::DocumentOpen(DocumentOpenRequest {
                workspace_id: client.workspace_id().clone(),
                path: WorkspaceRelativePath::parse("note.txt").unwrap(),
            }))
            .unwrap()
        else {
            panic!("open failed")
        };
        response.document
    };
    let original = open(&first);
    assert_eq!(open(&second), original);
    let first_events = first.subscribe().unwrap();
    let second_events = second.subscribe().unwrap();
    let transaction =
        DocumentTransaction::try_new(vec![DocumentTextEdit::try_new(0, 7, "updated").unwrap()])
            .unwrap();
    let request = RequestBody::DocumentEdit(DocumentEditRequest {
        document_id: original.document_id.clone(),
        base_revision: original.revision,
        transaction,
    });
    assert!(matches!(
        first.request(request.clone()).unwrap(),
        ResponseBody::DocumentEdit(_)
    ));
    let first_event = first_events
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let second_event = second_events
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    assert_eq!(first_event, second_event);
    let EventBody::DocumentEdited { revision, .. } = second_event.body else {
        panic!("expected first edit event")
    };
    let ResponseBody::Error(conflict) = second.request(request).unwrap() else {
        panic!("stale edit must fail")
    };
    assert_eq!(conflict.code.as_str(), protocol_wire::REVISION_CONFLICT);
    let second_edit = RequestBody::DocumentEdit(DocumentEditRequest {
        document_id: original.document_id.clone(),
        base_revision: revision,
        transaction: DocumentTransaction::try_new(vec![
            DocumentTextEdit::try_new(7, 7, "!").unwrap(),
        ])
        .unwrap(),
    });
    assert!(matches!(
        second.request(second_edit).unwrap(),
        ResponseBody::DocumentEdit(_)
    ));
    let first_event = first_events
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let second_event = second_events
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    assert_eq!(first_event, second_event);
    assert!(
        matches!(first_event.body, EventBody::DocumentEdited { base_revision, .. } if base_revision == revision)
    );
    drop(first);
    drop(second);
    let reconnected = host.connect(root.path()).unwrap();
    let restored = open(&reconnected);
    assert_eq!(restored.content, "updated!");
    assert_eq!(restored.document_id, original.document_id);
    assert!(restored.revision > original.revision);
}
