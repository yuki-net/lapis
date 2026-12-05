//! 実 QUIC 接続が必要な transport 検証。
//!
//! 認可・失効・セッション境界などの純粋ロジックは socket も
//! 証明書も要らない `src/` の単体テストが持つ。

mod common;

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;

use client_core::AsyncHostConnection;
use common::{connect_workspace, hello, live_setup, pair, recv, request};
use host_remote::*;
use protocol_wire::*;

/// 信頼していない証明書・server name が違う接続は拒否され、一致するものだけ通る。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn untrusted_certificate_or_wrong_server_name_is_rejected() {
    let live = live_setup();
    let server = live.bind_quic().await;
    let address = server.listening_address().unwrap();

    let other = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    assert!(
        QuicClient::connect(
            address,
            "localhost",
            other.cert.der().clone(),
            RemoteLimits::default()
        )
        .await
        .is_err(),
        "別の証明書を信頼してはいけない"
    );
    assert!(
        QuicClient::connect(
            address,
            "wrong-host",
            live.cert.clone(),
            RemoteLimits::default()
        )
        .await
        .is_err(),
        "server name が一致しない接続は拒否する"
    );
    assert!(
        QuicClient::connect(
            address,
            "localhost",
            live.cert.clone(),
            RemoteLimits::default()
        )
        .await
        .is_ok()
    );
    server.shutdown().await;
}

/// 購読イベントは制御 stream ではなくイベント用 stream へ届く。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn subscription_events_arrive_on_the_event_stream() {
    let live = live_setup();
    let server = live.bind_quic().await;
    let address = server.listening_address().unwrap();
    let (mut client, _) = pair(&live, address, "event-stream").await;
    connect_workspace(&mut client, &live.workspace).await;

    assert!(matches!(
        request(
            &mut client,
            2,
            RequestBody::DocumentCreate(DocumentCreateRequest {
                workspace_id: live.workspace.clone(),
                path: WorkspaceRelativePath::parse("event-stream.ts").unwrap(),
                encoding: DocumentEncoding::Utf8,
                content: "streamed".to_owned(),
            }),
        )
        .await,
        ResponseBody::DocumentCreate(_)
    ));

    let message = tokio::time::timeout(Duration::from_secs(5), client.recv_bulk())
        .await
        .expect("event stream timed out")
        .expect("event stream closed");
    assert!(matches!(
        message,
        ServerMessage::Event(EventEnvelope {
            body: EventBody::DocumentReplaced { .. },
            ..
        })
    ));
    server.shutdown().await;
}

/// 失効済み client は event を受け取れず、UNAUTHORIZED で切断される。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn revoked_client_stops_receiving_events_and_gets_unauthorized() {
    let live = live_setup();
    let server = live.bind_quic().await;
    let address = server.listening_address().unwrap();

    let (mut revoked, mut paired) = pair(&live, address, "revoked").await;
    let credential_id = paired
        .credential
        .take()
        .expect("pairing issues a credential")
        .credential_id()
        .unwrap();
    connect_workspace(&mut revoked, &live.workspace).await;

    let (mut writer, _) = pair(&live, address, "writer").await;
    connect_workspace(&mut writer, &live.workspace).await;

    assert!(live.auth.lock().unwrap().revoke(&credential_id));

    let ResponseBody::DocumentCreate(_) = request(
        &mut writer,
        2,
        RequestBody::DocumentCreate(DocumentCreateRequest {
            workspace_id: live.workspace.clone(),
            path: WorkspaceRelativePath::parse("private.ts").unwrap(),
            encoding: DocumentEncoding::Utf8,
            content: "private content".to_owned(),
        }),
    )
    .await
    else {
        panic!("create failed")
    };
    assert!(
        matches!(recv(&mut revoked).await, ServerMessage::Error(ref error) if error.code.as_str() == UNAUTHORIZED),
        "失効した client には event の代わりに UNAUTHORIZED が届く"
    );
    server.shutdown().await;
}

/// server shutdown は接続を閉じ、session の attachment を先に回収する。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_shutdown_disconnects_sessions_before_returning() {
    let live = live_setup();
    let server = live.bind_quic().await;
    let address = server.listening_address().unwrap();

    let (mut client, paired) = pair(&live, address, "shutdown").await;
    let session = paired.hello.session_id.clone();
    connect_workspace(&mut client, &live.workspace).await;

    server.shutdown().await;
    assert!(
        !live.auth.lock().unwrap().disconnect(&session),
        "shutdown で session はもう除去されている"
    );
}

/// 切断後の再接続で dirty document が内容そのまま復元され、成功済み edit は replay されない。
#[test]
fn quic_connection_recovers_dirty_documents_on_reconnect() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let live = live_setup();
        let server = live.bind_quic().await;
        let address = server.listening_address().unwrap();
        let token = live
            .auth
            .lock()
            .unwrap()
            .begin_pairing(live.workspace.clone())
            .unwrap();
        let config = QuicConnectionConfig::pair(
            address,
            "localhost".to_owned(),
            live.cert.clone(),
            hello("sync-client"),
            Some(live.workspace.clone()),
            token.secret_bytes(),
        )
        .await
        .unwrap();
        let connection = QuicConnection::connect(config).unwrap();
        let receiver = connection.subscribe().unwrap();
        let ResponseBody::DocumentCreate(created) = connection
            .request(RequestBody::DocumentCreate(DocumentCreateRequest {
                workspace_id: live.workspace.clone(),
                path: WorkspaceRelativePath::parse("reconnect.ts").unwrap(),
                encoding: DocumentEncoding::Utf8,
                content: "let value = 1;".to_owned(),
            }))
            .unwrap()
        else {
            panic!("create failed")
        };
        let ResponseBody::DocumentEdit(edited) = connection
            .request(RequestBody::DocumentEdit(DocumentEditRequest {
                document_id: created.document.document_id.clone(),
                base_revision: created.document.revision,
                transaction: DocumentTransaction::try_new(vec![
                    DocumentTextEdit::try_new(12, 13, "42").unwrap(),
                ])
                .unwrap(),
            }))
            .unwrap()
        else {
            panic!("edit failed")
        };
        connection.disconnect().unwrap();
        loop {
            if receiver.recv_timeout(Duration::from_secs(2)).is_err() {
                break;
            }
        }
        let ResponseBody::SnapshotResync(response) = connection
            .request(RequestBody::SnapshotResync(SnapshotRequest {
                workspace_id: live.workspace.clone(),
                reason: SnapshotReason::Reconnect,
            }))
            .unwrap()
        else {
            panic!("resync failed")
        };
        let document = response
            .snapshot
            .documents
            .iter()
            .find(|document| document.document_id == created.document.document_id)
            .unwrap();
        assert_eq!(document.content, "let value = 42;");
        assert_eq!(document.revision, edited.revision);
        assert!(document.dirty);
        server.shutdown().await;
    });
}

/// 再接続の restore を遅らせ、取消し済み要求が送信されないことを確かめる handler。
struct DelayedRestoreHandler {
    workspace: WorkspaceId,
    close_requests: Arc<AtomicUsize>,
    connects: tokio::sync::watch::Sender<u32>,
    delay_next_connect: Arc<AtomicBool>,
    release_restore: Arc<tokio::sync::Notify>,
}

impl RemoteRequestHandler for DelayedRestoreHandler {
    fn handle(&self, _: SessionGrant, request: RequestEnvelope) -> RemoteResponseFuture<'_> {
        let workspace = self.workspace.clone();
        let close_requests = self.close_requests.clone();
        let connects = self.connects.clone();
        let delay_next_connect = self.delay_next_connect.clone();
        let release_restore = self.release_restore.clone();
        Box::pin(async move {
            let request_id = request.request_id;
            let summary = WorkspaceSummary {
                workspace_id: workspace.clone(),
                name: "delayed".to_owned(),
            };
            let body = match request.body {
                RequestBody::WorkspaceConnect(_) => {
                    connects.send_modify(|count| *count += 1);
                    if delay_next_connect.swap(false, Ordering::AcqRel) {
                        // Test が取消しを終えるまで restore を止める。
                        release_restore.notified().await;
                    }
                    ResponseBody::WorkspaceConnect(WorkspaceConnectResponse {
                        workspace: summary.clone(),
                        identity: WorkspaceIdentitySnapshot {
                            workspace_id: workspace.clone(),
                            name: summary.name.clone(),
                            root_name: summary.name.clone(),
                        },
                    })
                }
                RequestBody::SnapshotResync(_) => ResponseBody::SnapshotResync(SnapshotResponse {
                    snapshot: WorkspaceSnapshot {
                        event_watermark: EventSequence::new(0),
                        workspace: summary,
                        documents: Vec::new(),
                    },
                }),
                RequestBody::WorkspaceClose(_) => {
                    close_requests.fetch_add(1, Ordering::AcqRel);
                    ResponseBody::WorkspaceClose(WorkspaceCloseResponse {
                        workspace_id: workspace,
                    })
                }
                _ => ResponseBody::WorkspaceList(WorkspaceListResponse {
                    workspaces: vec![summary],
                }),
            };
            ResponseEnvelope { request_id, body }
        })
    }
}

/// restore 中に取消された要求は送信せず、同じ接続を使い続ける。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_request_is_not_sent_after_restore() {
    let live = live_setup();
    let close_requests = Arc::new(AtomicUsize::new(0));
    let delay_next_connect = Arc::new(AtomicBool::new(false));
    let release_restore = Arc::new(tokio::sync::Notify::new());
    let (connects, mut connect_watch) = tokio::sync::watch::channel(0u32);
    let server = QuicServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        live.tls.clone(),
        live.auth.clone(),
        Arc::new(DelayedRestoreHandler {
            workspace: live.workspace.clone(),
            close_requests: close_requests.clone(),
            connects,
            delay_next_connect: delay_next_connect.clone(),
            release_restore: release_restore.clone(),
        }),
        RemoteLimits::default(),
    )
    .await
    .unwrap();
    let address = server.listening_address().unwrap();
    let token = live
        .auth
        .lock()
        .unwrap()
        .begin_pairing(live.workspace.clone())
        .unwrap();
    let config = QuicConnectionConfig::pair(
        address,
        "localhost".to_owned(),
        live.cert.clone(),
        hello("cancelled-restore"),
        Some(live.workspace.clone()),
        token.secret_bytes(),
    )
    .await
    .unwrap();
    let connection = QuicConnection::connect(config).unwrap();
    connection.disconnect().unwrap();
    delay_next_connect.store(true, Ordering::Release);

    // restore の WorkspaceConnect が始まるまで待ってから要求を破棄する。
    let request_connection = connection.clone();
    let request = tokio::spawn(async move {
        AsyncHostConnection::request(
            &request_connection,
            RequestBody::WorkspaceClose(WorkspaceCloseRequest {
                workspace_id: live.workspace.clone(),
            }),
        )
        .await
    });
    tokio::time::timeout(
        Duration::from_secs(5),
        connect_watch.wait_for(|count| *count >= 2),
    )
    .await
    .expect("restore did not start")
    .expect("connect counter closed");
    request.abort();
    let _ = request.await;
    release_restore.notify_one();

    // 同じ接続のまま WorkspaceList が通り、再接続が増えていないことを確認する。
    assert!(matches!(
        connection
            .request(RequestBody::WorkspaceList(WorkspaceListRequest::default()))
            .unwrap(),
        ResponseBody::WorkspaceList(_)
    ));
    assert_eq!(*connect_watch.borrow(), 2, "接続が作り直されています");
    assert_eq!(close_requests.load(Ordering::Acquire), 0);
    server.shutdown().await;
}
