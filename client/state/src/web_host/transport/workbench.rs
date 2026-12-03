use std::cell::RefCell;
use std::rc::Rc;

use client_core::browser::BrowserConnection;
use protocol_types::editor_core::DocumentId;
use protocol_types::workbench::{WorkbenchUpdate, WorkbenchWritePlan};
use protocol_wire::{
    DocumentInspectRequest, RequestBody, ResponseBody, WorkbenchPutRequest, WorkbenchPutResponse,
};

use super::super::api_workspace;
use super::super::transport::request;
use crate::web_replica::{Replica, versioned_workbench};

/// 確定済みrevisionを基準にWorkbenchを書き込み、応答で競合状態を更新する。
pub(super) async fn write_workbench(
    connection: &BrowserConnection,
    replica: &Rc<RefCell<Replica>>,
    plan: WorkbenchWritePlan,
) -> Result<(), String> {
    let (workspace, revision, view) = {
        let replica = replica.borrow();
        let workspace = api_workspace(&replica.workspace);
        match plan {
            WorkbenchWritePlan::Update { revision, view } => (workspace, revision, view),
            WorkbenchWritePlan::Conflict(_) => return Err("Workbenchが競合しています".into()),
        }
    };
    let encoded = protocol_wire::encode_workbench_view(&view).map_err(|error| error.to_string())?;
    let body = request(
        connection,
        RequestBody::WorkbenchPut(WorkbenchPutRequest {
            workspace_id: workspace,
            expected_revision: revision,
            view: encoded,
        }),
    )
    .await?;
    let update = match body {
        ResponseBody::WorkbenchPut(WorkbenchPutResponse::Updated(snapshot)) => {
            WorkbenchUpdate::Updated(
                versioned_workbench(snapshot).ok_or("WorkbenchPut応答が不正です")?,
            )
        }
        ResponseBody::WorkbenchPut(WorkbenchPutResponse::Conflict(snapshot)) => {
            WorkbenchUpdate::Conflict(
                versioned_workbench(snapshot).ok_or("WorkbenchPut応答が不正です")?,
            )
        }
        _ => return Err("WorkbenchPut応答が不正です".into()),
    };
    replica.borrow_mut().workbench.finish(update)?;
    Ok(())
}

pub(super) async fn refresh_document(
    connection: &BrowserConnection,
    replica: &Rc<RefCell<Replica>>,
    local: &DocumentId,
    preserve_local: bool,
) -> Result<(), String> {
    let host = {
        let replica = replica.borrow();
        replica
            .documents
            .get(local)
            .and_then(|state| state.host.clone())
    };
    let Some(host) = host else {
        return Ok(());
    };
    let body = request(
        connection,
        RequestBody::DocumentInspect(DocumentInspectRequest { document_id: host }),
    )
    .await?;
    let ResponseBody::DocumentInspect(response) = body else {
        return Err("DocumentInspect応答が不正です".into());
    };
    let snapshot = response.document;
    let mut replica = replica.borrow_mut();
    if let Some(state) = replica.documents.get_mut(local) {
        crate::web_cache::apply_inspection(state, &snapshot, preserve_local);
    }
    Ok(())
}
