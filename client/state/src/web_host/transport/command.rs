use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use client_core::browser::BrowserConnection;
use futures_channel::mpsc;
use protocol_types::document::{ExternalChange, FileFingerprint};
use protocol_wire::{
    DocumentClaimRequest, DocumentEditRequest, DocumentOpenRequest, DocumentReleaseRequest,
    DocumentSaveRequest, DocumentTextEdit, DocumentTransaction, RequestBody, ResponseBody,
    Revision as ApiRevision, WorkspaceRelativePath, WorkspaceViewSubscribeRequest,
    WorkspaceViewUpdateRequest,
};

use super::super::api_workspace;
use super::super::transport::{ROOT, request};
use super::super::{DRAINING, SESSION_VIEW};
use super::events::notify_session_view;
use super::workbench::{refresh_document, write_workbench};
use crate::web_replica::{Replica, diff_chars, document_from_snapshot, owner_of};
use crate::web_switch::Command;

pub(super) async fn handle(
    connection: &BrowserConnection,
    replica: &Rc<RefCell<Replica>>,
    session_view_changes: &RefCell<Vec<mpsc::UnboundedSender<()>>>,
    command: Command,
) -> Result<(), String> {
    // 送信待ちを流し終えた後は、変更系Commandを成功扱いで捨てず呼び出し元へ返す。
    if DRAINING.with(Cell::get) && command.is_mutation() {
        return Err(crate::web_switch::SWITCHING_MESSAGE.into());
    }
    match command {
        Command::Barrier { done } => {
            let _ = done.send(());
        }
        Command::Open { local } => {
            let (relative, workspace) = {
                let replica = replica.borrow();
                let state = replica
                    .documents
                    .get(&local)
                    .ok_or("Documentがありません")?;
                let path = state.path.as_ref().ok_or("pathがありません")?;
                let relative = path
                    .strip_prefix(ROOT)
                    .map_err(|_| "Workspace外のpathです")?;
                (
                    WorkspaceRelativePath::from_path(relative).map_err(|_| "pathが不正です")?,
                    api_workspace(&replica.workspace),
                )
            };
            let body = request(
                connection,
                RequestBody::DocumentOpen(DocumentOpenRequest {
                    workspace_id: workspace,
                    path: relative,
                }),
            )
            .await?;
            let ResponseBody::DocumentOpen(response) = body else {
                return Err("DocumentOpen応答が不正です".into());
            };
            let snapshot = response.document;
            let mut replica = replica.borrow_mut();
            if let Some(state) = replica.documents.get_mut(&local) {
                state.host = Some(snapshot.document_id.clone());
                state.document = document_from_snapshot(&snapshot, state.path.clone());
                state.acked = snapshot.content.clone();
                state.host_revision = snapshot.revision;
                state.loaded = true;
                state.external_change = ExternalChange::Unchanged;
                state.owner = owner_of(&snapshot);
            }
        }
        Command::Sync { local } => loop {
            let (host, base, transaction, sent) = {
                let replica = replica.borrow();
                let Some(state) = replica.documents.get(&local) else {
                    return Ok(());
                };
                let (Some(host), true) = (state.host.clone(), state.loaded) else {
                    return Ok(());
                };
                let text = state.document.content_for_save();
                if text == state.acked {
                    return Ok(());
                }
                let (start, end, replacement) = diff_chars(&state.acked, &text);
                let edit = DocumentTextEdit::try_new(start, end, replacement.to_owned())
                    .map_err(|_| "編集範囲が不正です")?;
                let transaction =
                    DocumentTransaction::try_new(vec![edit]).map_err(|_| "編集範囲が不正です")?;
                (host, state.host_revision, transaction, text)
            };
            match request(
                connection,
                RequestBody::DocumentEdit(DocumentEditRequest {
                    document_id: host,
                    base_revision: base,
                    transaction,
                }),
            )
            .await
            {
                Ok(ResponseBody::DocumentEdit(response)) => {
                    let mut replica = replica.borrow_mut();
                    if let Some(state) = replica.documents.get_mut(&local) {
                        state.host_revision = response.revision;
                        state.acked = sent;
                    }
                    let pending = replica
                        .documents
                        .get(&local)
                        .is_some_and(|state| state.document.content_for_save() != state.acked);
                    if !pending {
                        return Ok(());
                    }
                }
                Ok(_) => return Err("DocumentEdit応答が不正です".into()),
                Err(_) => {
                    refresh_document(connection, replica, &local, true).await?;
                    return Ok(());
                }
            }
        },
        Command::Save { local } => {
            let (host, base, path) = {
                let replica = replica.borrow();
                let Some(state) = replica.documents.get(&local) else {
                    return Ok(());
                };
                let Some(host) = state.host.clone() else {
                    return Ok(());
                };
                (host, state.host_revision, state.path.clone())
            };
            match request(
                connection,
                RequestBody::DocumentSave(DocumentSaveRequest {
                    document_id: host,
                    base_revision: base,
                }),
            )
            .await
            {
                Ok(ResponseBody::DocumentSave(response)) => {
                    let mut replica = replica.borrow_mut();
                    if let Some(state) = replica.documents.get_mut(&local) {
                        state.host_revision = response.revision;
                        if let Some(path) = path {
                            let bytes = state.document.content_for_save().into_bytes();
                            let fingerprint = FileFingerprint::new(bytes.len() as u64, None, 0);
                            state.document.mark_saved(path, fingerprint);
                        }
                    }
                }
                Ok(_) => return Err("DocumentSave応答が不正です".into()),
                Err(_) => refresh_document(connection, replica, &local, true).await?,
            }
        }
        Command::Claim { local } => {
            let host = {
                let replica = replica.borrow();
                replica
                    .documents
                    .get(&local)
                    .and_then(|state| state.host.clone())
            };
            if let Some(host) = host {
                let _ = request(
                    connection,
                    RequestBody::DocumentClaim(DocumentClaimRequest { document_id: host }),
                )
                .await;
            }
            refresh_document(connection, replica, &local, true).await?;
        }
        Command::Release { local } => {
            let host = {
                let replica = replica.borrow();
                replica
                    .documents
                    .get(&local)
                    .and_then(|state| state.host.clone())
            };
            if let Some(host) = host {
                let _ = request(
                    connection,
                    RequestBody::DocumentRelease(DocumentReleaseRequest { document_id: host }),
                )
                .await;
            }
            refresh_document(connection, replica, &local, true).await?;
        }
        Command::Reload { local } => {
            refresh_document(connection, replica, &local, false).await?;
        }
        Command::Discard { local } => {
            let (host, base) = {
                let replica = replica.borrow();
                match replica.documents.get(&local) {
                    Some(state) => (state.host.clone(), state.host_revision),
                    None => (None, ApiRevision::new(0)),
                }
            };
            if let Some(host) = host {
                let _ = request(
                    connection,
                    RequestBody::DocumentDiscard(protocol_wire::DocumentDiscardRequest {
                        document_id: host,
                        base_revision: base,
                    }),
                )
                .await;
                refresh_document(connection, replica, &local, false).await?;
            }
        }
        Command::Close { local } => {
            let host = {
                let replica = replica.borrow();
                replica
                    .documents
                    .get(&local)
                    .and_then(|state| state.host.clone())
            };
            if let Some(host) = host {
                let _ = request(
                    connection,
                    RequestBody::DocumentClose(protocol_wire::DocumentCloseRequest {
                        document_id: host,
                    }),
                )
                .await;
            }
            let mut replica = replica.borrow_mut();
            if let Some(state) = replica.documents.remove(&local)
                && let Some(path) = state.path
            {
                replica.by_path.remove(&path);
            }
        }
        Command::SaveWorkbench { view } => {
            let plan = replica.borrow_mut().workbench.stage(view)?;
            write_workbench(connection, replica, plan).await?;
        }
        Command::RetryWorkbenchLocal => {
            let pending = replica.borrow_mut().workbench.prepare_retry()?;
            let plan = replica.borrow_mut().workbench.stage(pending)?;
            write_workbench(connection, replica, plan).await?;
        }
        Command::PublishView { view } => {
            let workspace = replica.borrow().workspace.clone();
            let body = request(
                connection,
                RequestBody::WorkspaceViewUpdate(WorkspaceViewUpdateRequest {
                    workspace_id: api_workspace(&workspace),
                    view,
                }),
            )
            .await;
            let body = match body {
                Ok(body) => body,
                Err(error) => {
                    // 送れなかった値は記録からも外し、後続の event を誤って捨てない。
                    // stale にして UI が次の機会に送り直せるようにする。
                    SESSION_VIEW.with(|session| {
                        session.borrow().abort_local();
                        session.borrow().watch().mark_stale();
                    });
                    notify_session_view(session_view_changes);
                    return Err(error);
                }
            };
            let ResponseBody::WorkspaceViewUpdate(response) = body else {
                SESSION_VIEW.with(|session| {
                    session.borrow().abort_local();
                    session.borrow().watch().mark_stale();
                });
                notify_session_view(session_view_changes);
                return Err("WorkspaceViewUpdate応答が不正です".into());
            };
            // 自分の送信は event で戻ってきても再適用しない。
            SESSION_VIEW.with(|session| session.borrow().accept_local(response.revision));
        }
        Command::ResyncView => {
            let workspace = replica.borrow().workspace.clone();
            let body = request(
                connection,
                RequestBody::WorkspaceViewSubscribe(WorkspaceViewSubscribeRequest {
                    workspace_id: api_workspace(&workspace),
                }),
            )
            .await;
            // 応答待ちの間に Workspace が変わっていたら、古い snapshot を適用しない。
            if replica.borrow().workspace != workspace {
                return Ok(());
            }
            let snapshot = match body {
                Ok(ResponseBody::WorkspaceViewSubscribe(snapshot)) => snapshot,
                _ => {
                    // 再同期できなかった。切断中と同じく古い可能性を表示に出す。
                    SESSION_VIEW.with(|session| session.borrow().watch().mark_stale());
                    notify_session_view(session_view_changes);
                    return Err("WorkspaceViewSubscribe応答が不正です".into());
                }
            };
            SESSION_VIEW.with(|session| {
                session.borrow_mut().subscribe_snapshot(
                    workspace,
                    snapshot.revision,
                    snapshot.view,
                );
            });
            // snapshot を反映したら UI に変更を知らせる。
            notify_session_view(session_view_changes);
        }
        Command::CloseView => {
            let workspace = replica.borrow().workspace.clone();
            let _ = request(
                connection,
                RequestBody::WorkspaceViewUnsubscribe(
                    protocol_wire::WorkspaceViewUnsubscribeRequest {
                        workspace_id: api_workspace(&workspace),
                    },
                ),
            )
            .await;
            SESSION_VIEW.with(|session| session.borrow_mut().reset());
            notify_session_view(session_view_changes);
        }
    }
    Ok(())
}
