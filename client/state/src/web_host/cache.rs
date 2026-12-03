//! 切り替え時に保持する Workspace 複製の再同期と退避。

use client_core::browser::BrowserConnection;
use protocol_types::document::ExternalChange;
use protocol_types::editor_core::WorkspaceId;
use protocol_wire::{
    DocumentInspectRequest, RequestBody, ResponseBody, SnapshotReason, SnapshotRequest,
    WorkbenchGetRequest,
};

use super::session::{CACHE, api_workspace};
use super::transport::request;
use crate::web_cache::CachedWorkspace;
use crate::web_replica::{Replica, versioned_workbench};

/// 保持から復元した Workspace を、既存の再同期機構で差分だけ最新にする。
pub(super) async fn resync_workspace(
    connection: &BrowserConnection,
    replica: &mut Replica,
    workspace: &WorkspaceId,
) -> Result<(), String> {
    let workspace_api = api_workspace(workspace);
    match request(
        connection,
        RequestBody::SnapshotResync(SnapshotRequest {
            workspace_id: workspace_api.clone(),
            reason: SnapshotReason::Reconnect,
        }),
    )
    .await
    {
        Ok(ResponseBody::SnapshotResync(response)) => {
            if &replica.workspace == workspace {
                let _ = crate::web_cache::apply_snapshot(replica, &response.snapshot);
            }
        }
        Ok(_) => {
            return Err("Workspace復帰後の再同期応答が不正です".to_owned());
        }
        Err(error) => {
            return Err(format!("Workspace復帰後の再同期に失敗しました: {error}"));
        }
    }
    attach_cached_documents(connection, replica).await?;
    match request(
        connection,
        RequestBody::WorkbenchGet(WorkbenchGetRequest {
            workspace_id: workspace_api,
        }),
    )
    .await
    {
        Ok(ResponseBody::WorkbenchGet(snapshot)) => {
            if &replica.workspace == workspace {
                let state = versioned_workbench(snapshot)
                    .ok_or_else(|| "Workspace復帰後のWorkbench状態が不正です".to_owned())?;
                replica.workbench.refresh(state).map_err(|error| {
                    format!("Workspace復帰後のWorkbench再同期に失敗しました: {error}")
                })?;
            }
        }
        Ok(_) => return Err("Workspace復帰後のWorkbench応答が不正です".to_owned()),
        Err(error) => {
            return Err(format!(
                "Workspace復帰後のWorkbench再同期に失敗しました: {error}"
            ));
        }
    }
    Ok(())
}

/// 保持していた Document を Host へ再アタッチする。
///
/// Workspace を離れると attachment は解除される。snapshot.resync は attachment を
/// 作らないため、復帰後に編集・保存できるよう document.inspect で確立する。
async fn attach_cached_documents(
    connection: &BrowserConnection,
    replica: &mut Replica,
) -> Result<(), String> {
    let hosts = replica
        .documents
        .values()
        .filter_map(|state| state.host.clone())
        .collect::<Vec<_>>();
    for host in hosts {
        match request(
            connection,
            RequestBody::DocumentInspect(DocumentInspectRequest {
                document_id: host.clone(),
            }),
        )
        .await
        {
            Ok(ResponseBody::DocumentInspect(response)) => {
                if let Some(state) = replica
                    .documents
                    .values_mut()
                    .find(|state| state.host.as_ref() == Some(&host))
                {
                    let _ = crate::web_cache::apply_inspection(state, &response.document, true);
                }
            }
            // Host から消えた Document は外部削除として残し、切替自体は継続する。
            Err(error) if error == protocol_wire::NOT_FOUND => {
                if let Some(state) = replica
                    .documents
                    .values_mut()
                    .find(|state| state.host.as_ref() == Some(&host))
                {
                    state.external_change = ExternalChange::Deleted;
                }
            }
            Ok(_) => {
                return Err("Workspace復帰後のDocument再アタッチ応答が不正です".to_owned());
            }
            Err(error) => {
                return Err(format!(
                    "Workspace復帰後のDocument再アタッチに失敗しました: {error}"
                ));
            }
        }
    }
    Ok(())
}

/// 複製を保持へ移す。上限を超えた分は古いものから破棄する。
pub(super) fn cache_workspace(cached: CachedWorkspace) {
    CACHE.with(|cache| {
        if let Some(evicted) = cache.borrow_mut().insert(cached) {
            web_sys::console::log_1(
                &format!(
                    "Workspace状態の保持上限を超えたため破棄しました: {}",
                    evicted.replica.workspace
                )
                .into(),
            );
        }
    });
}
