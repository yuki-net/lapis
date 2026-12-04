use std::{cell::RefCell, rc::Rc};

use client_core::browser::BrowserConnection;
use futures_channel::mpsc;
use futures_util::StreamExt;

use protocol_types::editor_core::SessionId;
use protocol_wire::{
    EventBody, EventEnvelope, RequestBody, ResponseBody, SnapshotReason, SnapshotRequest,
    WorkbenchGetRequest, WorkspaceViewSubscribeRequest,
};

use super::super::{SESSION_VIEW, disconnect_extensions};
use super::super::{api_workspace, transport::request};
use super::command::handle;
use super::workbench::refresh_document;
use crate::web_replica::{Replica, owner_of, versioned_workbench};
use crate::web_switch::Command;

pub(crate) async fn pump(
    connection: Rc<BrowserConnection>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    replica: Rc<RefCell<Replica>>,
    session_view_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
) {
    while let Some(command) = commands.next().await {
        if let Err(error) = handle(&connection, &replica, &session_view_changes, command).await {
            web_sys::console::warn_1(&format!("Host同期: {error}").into());
        }
    }
}

pub(super) fn notify_documents(documents: &RefCell<Vec<mpsc::UnboundedSender<()>>>) {
    documents
        .borrow_mut()
        .retain(|documents| documents.unbounded_send(()).is_ok());
}

pub(super) fn notify_session_view(view: &RefCell<Vec<mpsc::UnboundedSender<()>>>) {
    view.borrow_mut()
        .retain(|view| view.unbounded_send(()).is_ok());
}

/// `workbench.changed` で適用が確定したことを UI へ知らせる。
pub(super) fn notify_workbench(changes: &RefCell<Vec<mpsc::UnboundedSender<()>>>) {
    changes
        .borrow_mut()
        .retain(|change| change.unbounded_send(()).is_ok());
}

pub(crate) async fn event_pump(
    connection: Rc<BrowserConnection>,
    mut events: mpsc::Receiver<EventEnvelope>,
    replica: Rc<RefCell<Replica>>,
    document_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
    session_view_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
    workbench_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
) {
    let generation = super::super::session::connection_generation();
    while let Some(event) = events.next().await {
        // 拡張の client 実装は Desktop と同じ Host 連番を見る。本体の処理より先に
        // 分配し、どの event を取りこぼした場合も同じ位置で検出できるようにする。
        super::super::extension_events::forward(&event, generation);
        match event.body {
            // Terminal の出力は要求への応答ではなく、接続の event として届く。
            EventBody::TerminalOutput {
                terminal_id, event, ..
            } => super::super::extension_terminal::terminal_output(&terminal_id, event),
            EventBody::DocumentOwner { document_id, owner } => {
                if let Some(state) = replica
                    .borrow_mut()
                    .documents
                    .values_mut()
                    .find(|state| state.host.as_ref() == Some(&document_id))
                {
                    state.owner = owner.map(|owner| SessionId::new(owner.as_str()));
                }
            }
            EventBody::DocumentReplaced { document } => {
                if let Some(state) = replica
                    .borrow_mut()
                    .documents
                    .values_mut()
                    .find(|state| state.host.as_ref() == Some(&document.document_id))
                {
                    state.owner = owner_of(&document);
                }
            }
            // 保存された内容へ追従するため、開いている文書だけ正本を取り直す。
            // 未保存の入力を抱えた文書は、解決を急がず外部変更として知らせる。
            EventBody::DocumentSaved { document_id, .. } => {
                let local = replica
                    .borrow()
                    .documents
                    .iter()
                    .find(|(_, state)| state.host.as_ref() == Some(&document_id))
                    .map(|(local, _)| local.clone());
                if let Some(local) = local {
                    // 取得中に入力された未保存の変更を失わないよう、常に保持判定を
                    // 応答後の apply_inspection に任せる（未保存が無ければ保存内容を採用する）。
                    if let Err(error) = refresh_document(&connection, &replica, &local, true).await
                    {
                        web_sys::console::warn_1(
                            &format!("保存後の文書を再取得できません: {error}").into(),
                        );
                    }
                    notify_documents(&document_changes);
                }
            }
            EventBody::WorkbenchChanged { .. } => {
                let workspace = api_workspace(&replica.borrow().workspace);
                if let Ok(ResponseBody::WorkbenchGet(snapshot)) = request(
                    &connection,
                    RequestBody::WorkbenchGet(WorkbenchGetRequest {
                        workspace_id: workspace.clone(),
                    }),
                )
                .await
                    && let Ok(mut replica) = replica.try_borrow_mut()
                    && api_workspace(&replica.workspace) == workspace
                    && let Some(state) = versioned_workbench(snapshot)
                {
                    // 適用が確定した値だけを watch へ公開する。競合中は適用しない。
                    let applied = match super::super::bound_workbench_watch() {
                        Some(watch) => crate::workbench_sync::apply_remote_snapshot(
                            &mut replica.workbench,
                            &watch,
                            state,
                        ),
                        None => replica.workbench.refresh(state),
                    };
                    if matches!(applied, Ok(Some(_))) {
                        drop(replica);
                        notify_workbench(&workbench_changes);
                    }
                }
            }
            EventBody::WorkspaceViewChanged {
                workspace_id,
                revision,
                view,
            } => {
                let current = replica.borrow().workspace.clone();
                if current.as_str() == workspace_id.as_str() {
                    SESSION_VIEW.with(|session| {
                        session.borrow_mut().apply_event(&current, revision, view);
                    });
                    // タブ構成が変わったことを UI に知らせ、適用させる。
                    notify_session_view(&session_view_changes);
                }
            }
            EventBody::SnapshotRequired { .. } => {
                // イベントを取りこぼした。Host の Snapshot で複製を取り直す。
                // 共有中のタブ構成も snapshot から取り直すまで古い可能性がある。
                SESSION_VIEW.with(|session| session.borrow().watch().mark_stale());
                notify_session_view(&session_view_changes);
                let delta = sync_snapshot(&connection, &replica).await;
                if delta.documents {
                    // Editor は DocumentConnection::subscribe を持たないため、
                    // 文書の変更を専用の通知で伝えて再同期させる。
                    notify_documents(&document_changes);
                }
                // 共有 view state を snapshot で戻し、取り直せたら通知する。
                if let Some(state) =
                    SESSION_VIEW.with(|session| session.borrow().workspace().cloned())
                {
                    let body = request(
                        &connection,
                        RequestBody::WorkspaceViewSubscribe(WorkspaceViewSubscribeRequest {
                            workspace_id: api_workspace(&state),
                        }),
                    )
                    .await;
                    // 応答待ちの間に Workspace が変わっていたら、古い snapshot を適用しない。
                    let unchanged = SESSION_VIEW
                        .with(|session| session.borrow().workspace().cloned())
                        .as_ref()
                        == Some(&state);
                    if unchanged {
                        match body {
                            Ok(ResponseBody::WorkspaceViewSubscribe(snapshot)) => {
                                SESSION_VIEW.with(|session| {
                                    session.borrow_mut().subscribe_snapshot(
                                        state,
                                        snapshot.revision,
                                        snapshot.view,
                                    );
                                });
                                notify_session_view(&session_view_changes);
                            }
                            _ => {
                                // 再同期できなかった。古い可能性を表示に出し続ける。
                                SESSION_VIEW.with(|session| session.borrow().watch().mark_stale());
                                notify_session_view(&session_view_changes);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // 接続が切れて event が来なくなった。共有中のタブ構成は最新ではない可能性がある。
    super::super::extension_events::disconnect(generation);
    disconnect_extensions(&connection);
    SESSION_VIEW.with(|session| session.borrow().watch().mark_stale());
    notify_session_view(&session_view_changes);
}

/// `snapshot.required` の後で、保持している複製を Host の Snapshot へ合わせる。
async fn sync_snapshot(
    connection: &BrowserConnection,
    replica: &Rc<RefCell<Replica>>,
) -> crate::web_cache::SnapshotDelta {
    let workspace = api_workspace(&replica.borrow().workspace);
    let Ok(ResponseBody::SnapshotResync(response)) = request(
        connection,
        RequestBody::SnapshotResync(SnapshotRequest {
            workspace_id: workspace.clone(),
            reason: SnapshotReason::EventGap,
        }),
    )
    .await
    else {
        return crate::web_cache::SnapshotDelta::default();
    };
    let Ok(mut replica) = replica.try_borrow_mut() else {
        return crate::web_cache::SnapshotDelta::default();
    };
    if api_workspace(&replica.workspace) != workspace {
        return crate::web_cache::SnapshotDelta::default();
    }
    crate::web_cache::apply_snapshot(&mut replica, &response.snapshot)
}
