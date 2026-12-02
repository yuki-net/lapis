//! WebSocket 接続の要求・イベント処理と、ローカル複製への反映。

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use client_core::{AsyncHostConnection, browser::BrowserConnection};
use futures_channel::mpsc;
use futures_util::StreamExt;
use types::document::{ExternalChange, FileFingerprint};
use types::editor_core::{DocumentId, SessionId};
use types::workbench::{WorkbenchUpdate, WorkbenchWritePlan};
use types::workspace::FileEntry;
use wire::{
    DocumentClaimRequest, DocumentEditRequest, DocumentInspectRequest, DocumentOpenRequest,
    DocumentReleaseRequest, DocumentSaveRequest, DocumentTextEdit, DocumentTransaction, EventBody,
    EventEnvelope, FileTreeEntry, FileTreeRequest, RequestBody, ResponseBody,
    Revision as ApiRevision, SnapshotReason, SnapshotRequest, WorkbenchGetRequest,
    WorkbenchPutRequest, WorkbenchPutResponse, WorkspaceId as ApiWorkspaceId,
    WorkspaceRelativePath, WorkspaceViewSubscribeRequest, WorkspaceViewUpdateRequest,
};

use crate::web_switch::Command;

use super::{MAX_PRELOAD_BYTES, ROOT, api_workspace};
use crate::web_replica::{
    DocumentState, PreloadPlan, Replica, diff_chars, document_from_snapshot, local_id, owner_of,
    preload_plan, versioned_workbench,
};
use crate::web_tree::{MAX_TREE_ENTRIES, TreeFetch, TreeLister, collect_tree};

mod command;
mod events;
mod workbench;

pub(super) use events::{event_pump, pump};

pub(super) async fn request(
    connection: &BrowserConnection,
    body: RequestBody,
) -> Result<ResponseBody, String> {
    match AsyncHostConnection::request(connection, body).await? {
        ResponseBody::Error(error) => Err(error.code.as_str().to_owned()),
        body => Ok(body),
    }
}

/// 実接続から directory 一覧を取り出す `TreeLister`。
struct HostTree<'a> {
    connection: &'a BrowserConnection,
    workspace: &'a ApiWorkspaceId,
}

impl TreeLister for HostTree<'_> {
    async fn list(
        &self,
        directory: Option<WorkspaceRelativePath>,
    ) -> Result<Vec<FileTreeEntry>, String> {
        let body = request(
            self.connection,
            RequestBody::FileTree(FileTreeRequest {
                workspace_id: self.workspace.clone(),
                path: directory,
            }),
        )
        .await?;
        match body {
            ResponseBody::FileTree(response) => Ok(response.entries),
            _ => Err("FileTree応答が不正です".into()),
        }
    }
}

/// Host のファイルツリーを Desktop と同じ depth-first pre-order で取得する。
/// path は Web の仮想 root 配下になる。上限による打ち切りは console へ残す。
pub(super) async fn fetch_tree(
    connection: &BrowserConnection,
    workspace: &ApiWorkspaceId,
) -> Result<Vec<FileEntry>, String> {
    let mut tree = TreeFetch::new();
    collect_tree(
        &HostTree {
            connection,
            workspace,
        },
        None,
        &mut tree,
    )
    .await?;
    if tree.truncated {
        web_sys::console::warn_1(
            &format!("ファイルツリーが上限{MAX_TREE_ENTRIES}件で打ち切られました").into(),
        );
    }
    Ok(tree.entries)
}

/// 初回表示に必要な最小限の文書だけを先読みする。
///
/// 対象は `preload_plan` が選ぶ 1 件だけ。共有タブ構成がある場合は active 文書を
/// 本文の上限なしで読み（初回描画の表示対象のため）、共有状態が無い場合だけ
/// README.md 等の initial 文書を `MAX_PRELOAD_BYTES` の対象として読む。
/// active 文書の取得失敗は接続を失敗させず、復元時の `Command::Open` に任せる。
pub(super) async fn preload(
    connection: &BrowserConnection,
    replica: &Rc<RefCell<Replica>>,
    workspace: &ApiWorkspaceId,
) -> Result<(), String> {
    let Some(plan) = preload_plan(&replica.borrow()) else {
        return Ok(());
    };
    let (path, relative, byte_capped, set_initial) = match plan {
        PreloadPlan::Active(path, relative) => (path, relative, false, false),
        PreloadPlan::Initial(path, relative) => (path, relative, true, true),
    };
    let body = request(
        connection,
        RequestBody::DocumentOpen(DocumentOpenRequest {
            workspace_id: workspace.clone(),
            path: relative,
        }),
    )
    .await;
    let body = match body {
        Ok(body) => body,
        Err(error) => {
            if byte_capped {
                return Err(error);
            }
            web_sys::console::warn_1(&format!("初回表示の文書を先読みできません: {error}").into());
            return Ok(());
        }
    };
    let ResponseBody::DocumentOpen(response) = body else {
        if byte_capped {
            return Err("DocumentOpen応答が不正です".into());
        }
        web_sys::console::warn_1(&"初回表示の文書の応答が不正です".into());
        return Ok(());
    };
    let snapshot = response.document;
    if byte_capped && snapshot.content.len() > MAX_PRELOAD_BYTES {
        return Ok(());
    }
    let mut replica = replica.borrow_mut();
    let local = local_id(&mut replica);
    let document = document_from_snapshot(&snapshot, Some(path.clone()));
    let state = DocumentState {
        host: Some(snapshot.document_id.clone()),
        path: Some(path.clone()),
        document,
        acked: snapshot.content.clone(),
        host_revision: snapshot.revision,
        loaded: true,
        external_change: ExternalChange::Unchanged,
        owner: owner_of(&snapshot),
    };
    replica.by_path.insert(path.clone(), local.clone());
    replica.documents.insert(local, state);
    if set_initial {
        replica.initial = Some(path);
    }
    Ok(())
}
