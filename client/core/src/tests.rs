use super::*;
use protocol_wire::{
    EventBody, ResponseEnvelope, WorkspaceId, WorkspaceListRequest, WorkspaceListResponse,
};

#[test]
fn disconnect_fails_pending_requests_without_reusing_identifiers() {
    let mut client = ClientCore::default();
    client.connected().unwrap();
    let (ClientMessage::Request(first), mut receive) = client
        .begin(RequestBody::WorkspaceList(WorkspaceListRequest::default()))
        .unwrap()
    else {
        panic!("request")
    };
    client.disconnect();
    assert!(matches!(
        receive.try_recv(),
        Ok(Some(Err(ClientError::Disconnected)))
    ));
    client.connected().unwrap();
    let (ClientMessage::Request(second), _) = client
        .begin(RequestBody::WorkspaceList(WorkspaceListRequest::default()))
        .unwrap()
    else {
        panic!("request")
    };
    assert_ne!(first.request_id, second.request_id);
    assert_eq!(client.pending.len(), 1);
}

#[test]
fn pending_limit_is_distinct_from_disconnection() {
    let mut client = ClientCore::default();
    client.connected().unwrap();
    let mut replies = Vec::new();
    for _ in 0..MAX_PENDING {
        let (_, reply) = client
            .begin(RequestBody::WorkspaceList(WorkspaceListRequest::default()))
            .unwrap();
        replies.push(reply);
    }
    assert!(matches!(
        client.begin(RequestBody::WorkspaceList(WorkspaceListRequest::default())),
        Err(ClientError::TooManyRequests)
    ));
    assert_ne!(
        ClientError::TooManyRequests.to_string(),
        ClientError::Disconnected.to_string()
    );
}

#[test]
fn response_is_matched_to_request_and_delivered() {
    let mut client = ClientCore::default();
    client.connected().unwrap();
    let (ClientMessage::Request(request), mut receive) = client
        .begin(RequestBody::WorkspaceList(WorkspaceListRequest::default()))
        .unwrap()
    else {
        panic!("request")
    };
    client
        .receive(ServerMessage::Response(ResponseEnvelope {
            request_id: request.request_id,
            body: ResponseBody::WorkspaceList(WorkspaceListResponse { workspaces: vec![] }),
        }))
        .unwrap();
    assert!(matches!(
        receive.try_recv(),
        Ok(Some(Ok(ResponseBody::WorkspaceList(_))))
    ));
}

/// Workspace へ接続する応答を返す。
fn connected_to(client: &mut ClientCore, workspace: &WorkspaceId) {
    let (ClientMessage::Request(request), _reply) = client
        .begin(RequestBody::WorkspaceConnect(
            protocol_wire::WorkspaceConnectRequest {
                workspace_id: workspace.clone(),
            },
        ))
        .unwrap()
    else {
        panic!("request")
    };
    client
        .receive(ServerMessage::Response(ResponseEnvelope {
            request_id: request.request_id,
            body: ResponseBody::WorkspaceConnect(protocol_wire::WorkspaceConnectResponse {
                workspace: protocol_wire::WorkspaceSummary {
                    workspace_id: workspace.clone(),
                    name: workspace.as_str().to_owned(),
                },
                identity: protocol_wire::WorkspaceIdentitySnapshot {
                    workspace_id: workspace.clone(),
                    name: workspace.as_str().to_owned(),
                    root_name: workspace.as_str().to_owned(),
                },
            }),
        }))
        .unwrap();
}

fn workspace_event(workspace: &WorkspaceId, sequence: u64) -> ServerMessage {
    ServerMessage::Event(EventEnvelope {
        event_sequence: EventSequence::new(sequence),
        body: EventBody::WorkspaceChanged {
            workspace_id: workspace.clone(),
        },
    })
}

#[test]
fn reconnecting_to_the_same_workspace_keeps_event_gap_detection() {
    let first = WorkspaceId::try_new("workspace-1").unwrap();
    let mut client = ClientCore::default();
    client.connected().unwrap();
    connected_to(&mut client, &first);
    client.set_watermark(EventSequence::new(100));

    // 同じ Workspace へ接続し直しても系列は続く。欠番は検出したままにする。
    connected_to(&mut client, &first);
    assert!(matches!(
        client.receive(workspace_event(&first, 103)),
        Err(ClientError::EventGap)
    ));
}

#[test]
fn switching_or_reconnecting_after_close_rebases_the_event_sequence() {
    let first = WorkspaceId::try_new("workspace-1").unwrap();
    let other = WorkspaceId::try_new("workspace-2").unwrap();
    let mut client = ClientCore::default();
    client.connected().unwrap();
    connected_to(&mut client, &first);
    client.set_watermark(EventSequence::new(100));

    // 別 Workspace へ切り替えると系列が変わるため、1 から受理する。
    connected_to(&mut client, &other);
    assert!(
        client
            .receive(workspace_event(&other, 1))
            .unwrap()
            .is_some()
    );

    // close 後は同じ Workspace へ戻っても系列が進んでいる可能性があるため取り直す。
    let (ClientMessage::Request(request), _reply) = client
        .begin(RequestBody::WorkspaceClose(
            protocol_wire::WorkspaceCloseRequest {
                workspace_id: other.clone(),
            },
        ))
        .unwrap()
    else {
        panic!("request")
    };
    client
        .receive(ServerMessage::Response(ResponseEnvelope {
            request_id: request.request_id,
            body: ResponseBody::WorkspaceClose(protocol_wire::WorkspaceCloseResponse {
                workspace_id: other.clone(),
            }),
        }))
        .unwrap();
    connected_to(&mut client, &other);
    assert!(
        client
            .receive(workspace_event(&other, 9))
            .unwrap()
            .is_some()
    );
}

/// 応答（制御 stream）と event（イベント stream）の順序は保証されない。Workspace 切替の
/// 直後に旧 Workspace の event が届いても、新 Workspace の連番を進めたり欠落と誤認しない。
#[test]
fn event_from_another_workspace_does_not_move_the_sequence() {
    let first = WorkspaceId::try_new("workspace-1").unwrap();
    let other = WorkspaceId::try_new("workspace-2").unwrap();
    let mut client = ClientCore::default();
    client.connected().unwrap();
    connected_to(&mut client, &first);
    client.set_watermark(EventSequence::new(100));

    // 切替直後に旧 Workspace の event が遅れて届く。
    connected_to(&mut client, &other);
    assert!(
        client
            .receive(workspace_event(&first, 101))
            .unwrap()
            .is_none(),
        "stale workspace event must be dropped"
    );
    assert_eq!(client.watermark(), None, "watermark must not advance");

    // 新 Workspace の連番はそのまま受理する。
    assert!(
        client
            .receive(workspace_event(&other, 1))
            .unwrap()
            .is_some()
    );
}

#[test]
fn event_gap_fails_pending_requests_and_disconnects() {
    let mut client = ClientCore::default();
    client.connected().unwrap();
    client.set_watermark(EventSequence::new(3));
    let (_, mut receive) = client
        .begin(RequestBody::WorkspaceList(WorkspaceListRequest::default()))
        .unwrap();
    let event = EventEnvelope {
        event_sequence: EventSequence::new(5),
        body: EventBody::WorkspaceChanged {
            workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
        },
    };
    assert!(matches!(
        client.receive(ServerMessage::Event(event)),
        Err(ClientError::EventGap)
    ));
    assert!(matches!(
        receive.try_recv(),
        Ok(Some(Err(ClientError::Disconnected)))
    ));
}

#[test]
fn snapshot_watermark_is_installed_before_the_waiter_is_polled() {
    use protocol_wire::{
        SnapshotReason, SnapshotRequest, SnapshotResponse, WorkspaceSnapshot, WorkspaceSummary,
    };

    let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
    let mut client = ClientCore::default();
    client.connected().unwrap();
    let (ClientMessage::Request(request), _unpolled_reply) = client
        .begin(RequestBody::SnapshotResync(SnapshotRequest {
            workspace_id: workspace_id.clone(),
            reason: SnapshotReason::Initial,
        }))
        .unwrap()
    else {
        panic!("request")
    };
    client
        .receive(ServerMessage::Response(ResponseEnvelope {
            request_id: request.request_id,
            body: ResponseBody::SnapshotResync(SnapshotResponse {
                snapshot: WorkspaceSnapshot {
                    event_watermark: EventSequence::new(5),
                    workspace: WorkspaceSummary {
                        workspace_id: workspace_id.clone(),
                        name: "test".into(),
                    },
                    documents: vec![],
                },
            }),
        }))
        .unwrap();
    let event = |sequence| {
        ServerMessage::Event(EventEnvelope {
            event_sequence: EventSequence::new(sequence),
            body: EventBody::WorkspaceChanged {
                workspace_id: workspace_id.clone(),
            },
        })
    };
    assert!(client.receive(event(5)).unwrap().is_none());
    assert!(client.receive(event(6)).unwrap().is_some());
}

#[test]
fn extension_event_is_tracked_like_any_other_event() {
    use protocol_wire::{ExtensionEventPayload, HostExtensionEventRequest};

    let workspace = WorkspaceId::try_new("workspace-1").unwrap();
    let mut client = ClientCore::default();
    client.connected().unwrap();
    connected_to(&mut client, &workspace);

    let publish = |client: &mut ClientCore| {
        client
            .begin(RequestBody::HostExtensionEvent(HostExtensionEventRequest {
                workspace_id: workspace.clone(),
                extension_id: "dev.example.git".into(),
                topic: "status.changed".into(),
                payload: ExtensionEventPayload::try_new(serde_json::json!({"branch":"main"}))
                    .unwrap(),
            }))
            .unwrap()
    };
    let (ClientMessage::Request(sent), mut reply) = publish(&mut client) else {
        panic!("request")
    };
    client
        .receive(ServerMessage::Response(ResponseEnvelope {
            request_id: sent.request_id.clone(),
            body: ResponseBody::HostExtensionEvent(protocol_wire::HostExtensionEventResponse {
                workspace_id: workspace.clone(),
                extension_id: "dev.example.git".into(),
                topic: "status.changed".into(),
                event_sequence: protocol_wire::EventSequence::new(1),
            }),
        }))
        .unwrap();
    assert!(matches!(
        reply.try_recv(),
        Ok(Some(Ok(ResponseBody::HostExtensionEvent(_))))
    ));

    // extension.event は他の event と同じ連番系列で届き、欠落も検出する。
    let event = |sequence: u64| {
        ServerMessage::Event(EventEnvelope {
            event_sequence: EventSequence::new(sequence),
            body: EventBody::ExtensionEvent {
                workspace_id: protocol_wire::WorkspaceId::try_new("workspace-1").unwrap(),
                extension_id: "dev.example.git".into(),
                topic: "status.changed".into(),
                payload: ExtensionEventPayload::try_new(serde_json::json!({"branch":"main"}))
                    .unwrap(),
            },
        })
    };
    let received = client.receive(event(2)).unwrap().expect("event を返す");
    assert!(matches!(received.body, EventBody::ExtensionEvent { .. }));
    assert!(matches!(
        client.receive(event(4)),
        Err(ClientError::EventGap)
    ));
}

#[test]
fn snapshot_for_another_workspace_is_rejected_before_advancing_watermark() {
    use protocol_wire::{
        SnapshotReason, SnapshotRequest, SnapshotResponse, WorkspaceSnapshot, WorkspaceSummary,
    };
    let mut client = ClientCore::default();
    client.connected().unwrap();
    let (ClientMessage::Request(request), mut reply) = client
        .begin(RequestBody::SnapshotResync(SnapshotRequest {
            workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
            reason: SnapshotReason::Initial,
        }))
        .unwrap()
    else {
        panic!("request")
    };
    let result = client.receive(ServerMessage::Response(ResponseEnvelope {
        request_id: request.request_id,
        body: ResponseBody::SnapshotResync(SnapshotResponse {
            snapshot: WorkspaceSnapshot {
                event_watermark: EventSequence::new(500),
                workspace: WorkspaceSummary {
                    workspace_id: WorkspaceId::try_new("workspace-2").unwrap(),
                    name: "other".into(),
                },
                documents: vec![],
            },
        }),
    }));
    assert!(matches!(result, Err(ClientError::Protocol)));
    assert!(matches!(
        reply.try_recv(),
        Ok(Some(Err(ClientError::Protocol)))
    ));
    assert!(client.event_sequence.is_none());
}
