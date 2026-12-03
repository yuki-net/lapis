//! 実 QUIC 接続が必要な transport 検証。
//!
//! 認可・失効・セッション境界などの純粋ロジックは socket も
//! 証明書も要らない `src/` の単体テストが持つ。

mod common;

use std::time::Duration;

use common::{connect_workspace, hello, live_setup, pair, recv, request};
use remote::*;
use wire::*;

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

    let (mut revoked, paired) = pair(&live, address, "revoked").await;
    let credential_id = paired.credential_id().unwrap();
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
