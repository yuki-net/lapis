//! Workspace の切り替えと、失敗時の復帰。

use std::{cell::RefCell, rc::Rc};

use client_core::browser::BrowserConnection;
use futures_channel::oneshot;
use protocol_types::editor_core::WorkspaceId;
use protocol_types::workspace::WorkspaceIdentity;
use protocol_wire::{
    RequestBody, ResponseBody, WorkbenchGetRequest, WorkspaceCloseRequest, WorkspaceConnectRequest,
    WorkspaceId as ApiWorkspaceId, WorkspaceViewUnsubscribeRequest,
};

use super::cache::{cache_workspace, resync_workspace};
use super::session::{
    BACKEND, CACHE, DRAINING, PREVIOUS, PreviousWorkspace, SESSION_VIEW, SWITCHING, api_workspace,
    resync_session_view,
};
use super::transport::{fetch_tree, preload, request};
use crate::web_cache::CachedWorkspace;
use crate::web_replica::{Replica, versioned_workbench};
use crate::web_switch::{self, Command};

/// 同一接続のまま別の Workspace へ切り替える。
///
/// 接続中の Workspace は `workspace.close` で attachment だけを解除し、
/// 同じ Session のまま `workspace.connect` で切り替え先へ接続する。
/// ページ遷移や再接続は行わない。
pub async fn switch_workspace(workspace_id: &str) -> Result<(), String> {
    let requested =
        ApiWorkspaceId::try_new(workspace_id.to_owned()).map_err(|_| "Workspace IDが不正です")?;
    let (connection, current, can_switch, commands) = BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend.as_ref().ok_or("Hostに接続していません")?;
        Ok::<_, String>((
            state.connection.clone(),
            state.workspace.clone(),
            state.can_switch,
            state.commands.clone(),
        ))
    })?;
    if !can_switch {
        return Err("この接続ではWorkspaceを切り替えられません".to_owned());
    }
    if current.as_str() == requested.as_str() {
        return Ok(());
    }
    if SWITCHING.with(|switching| switching.replace(true)) {
        return Err("Workspaceを切り替えています".to_owned());
    }
    // 前回の切替が残した複製も、次の切替を始める前に保持へ移す。
    PREVIOUS.with(|previous| {
        if let Some(previous) = previous.borrow_mut().take() {
            cache_workspace(CachedWorkspace {
                replica: previous.replica,
            });
        }
    });
    // 切替前の編集・保存要求を旧 Workspace へ送り切ってから attachment を閉じる。
    let (done, drained) = oneshot::channel();
    if commands.unbounded_send(Command::Barrier { done }).is_err() {
        SWITCHING.with(|switching| switching.set(false));
        return Err("Workspace切替の待機を開始できません".to_owned());
    }
    if drained.await.is_err() {
        SWITCHING.with(|switching| switching.set(false));
        return Err("Workspace切替の待機に失敗しました".to_owned());
    }
    DRAINING.with(|draining| draining.set(true));
    let result = switch_workspace_inner(&connection, &current, &requested).await;
    DRAINING.with(|draining| draining.set(false));
    SWITCHING.with(|switching| switching.set(false));
    result
}

async fn switch_workspace_inner(
    connection: &BrowserConnection,
    current: &WorkspaceId,
    requested: &ApiWorkspaceId,
) -> Result<(), String> {
    let current_api = api_workspace(current);
    // 離れる Workspace の共有購読を解除する。閉じたら以後 delta は届かない。
    let _ = request(
        connection,
        RequestBody::WorkspaceViewUnsubscribe(WorkspaceViewUnsubscribeRequest {
            workspace_id: current_api.clone(),
        }),
    )
    .await;
    SESSION_VIEW.with(|session| session.borrow_mut().reset());
    request(
        connection,
        RequestBody::WorkspaceClose(WorkspaceCloseRequest {
            workspace_id: current_api.clone(),
        }),
    )
    .await?;
    let workspace_identity = match request(
        connection,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: requested.clone(),
        }),
    )
    .await
    {
        Ok(ResponseBody::WorkspaceConnect(response)) => WorkspaceIdentity {
            id: WorkspaceId::new(requested.as_str()),
            name: response.identity.name,
            root_name: response.identity.root_name,
        },
        Ok(ResponseBody::Error(error)) => {
            return Err(fail_switch(
                connection,
                &current_api,
                None,
                error.code.as_str().to_owned(),
            )
            .await);
        }
        Ok(_) => {
            return Err(fail_switch(
                connection,
                &current_api,
                None,
                "Workspace identityを取得できません".to_owned(),
            )
            .await);
        }
        Err(error) => {
            return Err(fail_switch(connection, &current_api, None, error).await);
        }
    };
    let workspace = WorkspaceId::new(requested.as_str());

    // 保持済みの複製があれば表示状態をそのまま復元し、離れていた間の差分だけを取り直す。
    if let Some(cached) = CACHE.with(|cache| cache.borrow_mut().take(&workspace)) {
        let mut replica = cached.replica;
        // 復元した複製を先に最新化してから設置する。切替中に旧 Workspace の
        // 読み取りが新しい複製の同じ local ID を参照しないようにする。
        if let Err(error) = resync_workspace(connection, &mut replica, &workspace).await {
            // 再同期できない複製は設置せず、保持へ戻して元の Workspace へ復旧する。
            cache_workspace(CachedWorkspace { replica });
            return Err(fail_switch(connection, &current_api, Some(requested), error).await);
        }
        install_workspace(current, workspace, workspace_identity, replica, true)?;
        resync_session_view();
        return Ok(());
    }

    let entries = match fetch_tree(connection, requested).await {
        Ok(entries) => entries,
        Err(error) => {
            return Err(fail_switch(connection, &current_api, Some(requested), error).await);
        }
    };
    let workbench = match request(
        connection,
        RequestBody::WorkbenchGet(WorkbenchGetRequest {
            workspace_id: requested.clone(),
        }),
    )
    .await
    {
        Ok(ResponseBody::WorkbenchGet(snapshot)) => versioned_workbench(snapshot),
        _ => None,
    };
    let replica = BACKEND
        .with(|backend| backend.borrow().as_ref().map(|state| state.replica.clone()))
        .ok_or("Hostに接続していません")?;
    // 表示中の Root を組み直せなかった場合に戻せるよう、切替前の複製を残す。
    let (next, session) = {
        let replica = replica.borrow();
        (replica.next, replica.session.clone())
    };
    let mut next_replica = Replica::new(workspace.clone(), entries, session);
    next_replica.next = next;
    next_replica.workbench = protocol_types::workbench::WorkbenchReplica::default();
    if let Some(state) = workbench {
        let _ = next_replica.workbench.open(state);
    }
    let replica = install_workspace(current, workspace, workspace_identity, next_replica, false)?;
    if let Err(error) = preload(connection, &replica, requested).await {
        web_sys::console::warn_1(
            &format!("Workspace切替後の初期ファイルを開けません: {error}").into(),
        );
    }
    resync_session_view();
    Ok(())
}

/// 切替先の複製を Backend へ設置し、切替前の複製を rollback 用に退避する。
fn install_workspace(
    current: &WorkspaceId,
    workspace: WorkspaceId,
    workspace_identity: WorkspaceIdentity,
    next_replica: Replica,
    target_was_cached: bool,
) -> Result<Rc<RefCell<Replica>>, String> {
    let (replica, previous_identity, previous_replica) = BACKEND.with(|backend| {
        let mut backend = backend.borrow_mut();
        let state = backend.as_mut().ok_or("Hostに接続していません")?;
        let previous_replica = std::mem::replace(&mut *state.replica.borrow_mut(), next_replica);
        let previous_identity =
            std::mem::replace(&mut state.workspace_identity, workspace_identity);
        state.workspace = workspace;
        Ok::<_, String>((state.replica.clone(), previous_identity, previous_replica))
    })?;
    PREVIOUS.with(|previous| {
        *previous.borrow_mut() = Some(PreviousWorkspace {
            workspace: current.clone(),
            workspace_identity: previous_identity,
            replica: previous_replica,
            target_was_cached,
        });
    });
    Ok(replica)
}

/// 切替先への接続に失敗したとき、開いたままの切替先を閉じて元の Workspace へ戻す。
///
/// `attempted` は接続に成功した切替先だけを渡す。接続自体に失敗した場合は
/// 切替先が開いていないため、閉じずに元の Workspace へ接続し直す。
async fn restore_connection(
    connection: &BrowserConnection,
    current: &ApiWorkspaceId,
    attempted: Option<&ApiWorkspaceId>,
) -> Result<(), String> {
    for step in web_switch::rollback_steps(current, attempted) {
        let body = request(connection, web_switch::attachment_request(&step))
            .await
            .map_err(|error| match &step {
                web_switch::AttachmentStep::Close(_) => {
                    format!("接続中のWorkspaceを閉じられません: {error}")
                }
                web_switch::AttachmentStep::Connect(_) => {
                    format!("元のWorkspaceへ接続できません: {error}")
                }
            })?;
        if matches!(step, web_switch::AttachmentStep::Connect(_)) {
            web_switch::ensure_connected(body)?;
        }
    }
    Ok(())
}

/// 切替失敗を呼び出し元へ返す。復帰にも失敗した場合は古い複製での操作を止める。
async fn fail_switch(
    connection: &BrowserConnection,
    current: &ApiWorkspaceId,
    attempted: Option<&ApiWorkspaceId>,
    error: String,
) -> String {
    match restore_connection(connection, current, attempted).await {
        Ok(()) => {
            // 旧 Workspace の購読を解除済みなので、戻った先で再開する。
            resync_session_view();
            error
        }
        Err(recovery) => {
            BACKEND.with(|backend| *backend.borrow_mut() = None);
            format!(
                "{error}（元のWorkspaceへ戻れませんでした: {recovery}。ページを再読み込みしてください）"
            )
        }
    }
}

/// Root の再構築が成功したので、切替前の複製を保持へ移す。
pub fn finish_workspace_switch() {
    let previous = PREVIOUS.with(|previous| previous.borrow_mut().take());
    if let Some(previous) = previous {
        cache_workspace(CachedWorkspace {
            replica: previous.replica,
        });
    }
}

/// Root の再構築に失敗したとき、attachment と複製を元の Workspace へ戻す。
pub async fn rollback_workspace_switch() -> Result<(), String> {
    let (connection, current, commands) = BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend.as_ref().ok_or("Hostに接続していません")?;
        Ok::<_, String>((
            state.connection.clone(),
            state.workspace.clone(),
            state.commands.clone(),
        ))
    })?;
    let previous = PREVIOUS
        .with(|previous| {
            previous
                .borrow()
                .as_ref()
                .map(|previous| previous.workspace.clone())
        })
        .ok_or("切替前のWorkspaceがありません")?;
    if SWITCHING.with(|switching| switching.replace(true)) {
        return Err("Workspaceを切り替えています".to_owned());
    }
    let (done, drained) = oneshot::channel();
    if commands.unbounded_send(Command::Barrier { done }).is_err() {
        SWITCHING.with(|switching| switching.set(false));
        return Err("Workspace切替の待機を開始できません".to_owned());
    }
    if drained.await.is_err() {
        SWITCHING.with(|switching| switching.set(false));
        return Err("Workspace切替の待機に失敗しました".to_owned());
    }
    DRAINING.with(|draining| draining.set(true));
    let result = rollback_workspace_inner(&connection, &api_workspace(&current), &previous).await;
    DRAINING.with(|draining| draining.set(false));
    SWITCHING.with(|switching| switching.set(false));
    result
}

async fn rollback_workspace_inner(
    connection: &BrowserConnection,
    current: &ApiWorkspaceId,
    previous: &WorkspaceId,
) -> Result<(), String> {
    let previous_api = api_workspace(previous);
    // 切替先に接続中なので、先に閉じてから元の Workspace へ戻す。
    restore_connection(connection, &previous_api, Some(current)).await?;
    let previous = PREVIOUS
        .with(|previous| previous.borrow_mut().take())
        .ok_or("切替前のWorkspace状態がありません")?;
    let PreviousWorkspace {
        workspace: previous_workspace,
        workspace_identity: previous_identity,
        replica: previous_replica,
        target_was_cached,
    } = previous;
    let target = BACKEND.with(|backend| {
        let mut backend = backend.borrow_mut();
        let state = backend.as_mut().ok_or("Hostに接続していません")?;
        // 保持から復元した切替先は、rollback 後も次の復帰で使えるよう保持へ戻す。
        let target = if target_was_cached {
            Some(std::mem::replace(
                &mut *state.replica.borrow_mut(),
                previous_replica,
            ))
        } else {
            *state.replica.borrow_mut() = previous_replica;
            None
        };
        state.workspace = previous_workspace;
        state.workspace_identity = previous_identity;
        Ok::<_, String>(target)
    })?;
    if let Some(replica) = target {
        cache_workspace(CachedWorkspace { replica });
    }
    // 復帰した Workspace の購読を再開する。切替時に解除済みのため。
    resync_session_view();
    Ok(())
}
