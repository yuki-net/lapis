//! Host への接続設定と初期接続。

use std::{cell::RefCell, rc::Rc};

use client_core::browser::{WebClientConnectOptions, connect_web_client};
use client_core::browser_endpoint::WebTransportEndpoint;
use futures_channel::mpsc;
use protocol_types::editor_core::{SessionId, WorkspaceId};
use protocol_types::workspace::WorkspaceIdentity;
use protocol_wire::{
    ClientKind, HostExtensionsListRequest, HostExtensionsListResponse, RequestBody, ResponseBody,
    WorkbenchGetRequest, WorkspaceConnectRequest, WorkspaceId as ApiWorkspaceId,
    WorkspaceListRequest,
};

use super::extensions::refresh_extensions;
use super::session::{BACKEND, BackendState, CACHE, resync_session_view};
use super::transport::{event_pump, fetch_tree, preload, pump, request};
use crate::web_cache::WorkspaceCache;
use crate::web_replica::{Replica, versioned_workbench};

/// Web UI が Host/Workspace の識別子と切り替え可否を表示するための情報。
#[derive(serde::Serialize)]
pub struct ConnectionInfo {
    pub host_name: String,
    pub host_id: Option<String>,
    pub workspace_name: String,
    pub workspace_id: String,
    pub can_switch: bool,
    pub workspaces: Vec<WorkspaceChoice>,
}

#[derive(serde::Serialize)]
pub struct WorkspaceChoice {
    pub id: String,
    pub name: String,
}

/// Host接続の設定。ページのクエリかlocalStorageから渡される。
pub struct HostConfig {
    /// 表示と保存に使う接続先の識別子。表示名の解決にだけ使う。
    pub url: String,
    /// WebTransport の接続先と、信頼する証明書ハッシュ。
    pub endpoint: WebTransportEndpoint,
    pub workspace: String,
    pub client_id: String,
    pub token: Option<String>,
    pub credential: Option<String>,
    pub id_token: Option<String>,
}

/// Hostへ接続し、初期状態を取得してバックエンドを設置する。pairing時はcredentialを返す。
pub async fn connect(config: HostConfig) -> Result<Option<String>, String> {
    let requested_workspace = if config.workspace.trim().is_empty() {
        None
    } else {
        Some(
            ApiWorkspaceId::try_new(config.workspace.clone())
                .map_err(|_| "Workspace IDが不正です")?,
        )
    };
    let connected = connect_web_client(WebClientConnectOptions {
        endpoint: &config.endpoint,
        workspace: requested_workspace.clone(),
        client_id: &config.client_id,
        client_name: protocol_types::app_identity::WEB.hello_client_name(),
        client_kind: ClientKind::Web,
        token: config.token.as_deref(),
        credential: config.credential.as_deref(),
        id_token: config.id_token.as_deref(),
        capabilities: client_core::web_capabilities::CAPABILITIES,
    })
    .await?;
    // 表示名は Host のネゴシエーション応答を使う。旧 Host は返さないため URL で補う。
    let host_name = connected
        .host_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| crate::host_name_from_url(&config.url));
    let mut connection = Rc::new(connected.connection);
    let ResponseBody::WorkspaceList(workspace_list) = request(
        &connection,
        RequestBody::WorkspaceList(WorkspaceListRequest::default()),
    )
    .await?
    else {
        return Err("Workspace一覧を取得できません".to_owned());
    };
    let api_workspace = match connected.workspace_id.or(requested_workspace) {
        Some(workspace) => workspace,
        None => {
            // credential が Workspace に固定されていない場合は Host の一覧から選ぶ。
            workspace_list
                .workspaces
                .first()
                .map(|workspace| workspace.workspace_id.clone())
                .ok_or_else(|| "HostにWorkspaceが登録されていません".to_owned())?
        }
    };
    let can_switch = connected
        .capabilities
        .iter()
        .any(|capability| capability.as_str() == protocol_wire::capability::WORKSPACES_SWITCH);
    let host_id = connected.host_id.clone();
    let can_read_extensions = connected
        .capabilities
        .iter()
        .any(|capability| capability.as_str() == protocol_wire::capability::EXTENSIONS_READ);
    let can_manage_extensions = connected
        .capabilities
        .iter()
        .any(|capability| capability.as_str() == protocol_wire::capability::EXTENSIONS_MANAGE);
    let extensions = if can_read_extensions {
        match request(
            &connection,
            RequestBody::HostExtensions(HostExtensionsListRequest::default()),
        )
        .await
        {
            Ok(ResponseBody::HostExtensions(response)) => response,
            Ok(_) => {
                web_sys::console::warn_1(&"Host の拡張一覧の応答が不正です".into());
                HostExtensionsListResponse::default()
            }
            Err(error) => {
                web_sys::console::warn_1(
                    &format!("Host の拡張一覧を取得できません: {error}").into(),
                );
                HostExtensionsListResponse::default()
            }
        }
    } else {
        HostExtensionsListResponse::default()
    };
    let fresh_credential = connected.credential.clone();
    let workspaces = workspace_list.workspaces;
    // 前の接続の購読が新しい接続の event を受け取らないようにする。
    super::extension_events::clear();
    super::session::CONNECTION.with(|connection| {
        connection.set(connection.get().wrapping_add(1));
    });
    // 保持の上限は、接続先が持つ Workspace の数とする。active は含めない。
    CACHE.with(|cache| *cache.borrow_mut() = WorkspaceCache::new(workspaces.len()));
    let workspace = WorkspaceId::new(api_workspace.as_str());
    let events = Rc::get_mut(&mut connection).and_then(|connection| connection.take_events());
    let workspace_identity = match request(
        &connection,
        RequestBody::WorkspaceConnect(WorkspaceConnectRequest {
            workspace_id: api_workspace.clone(),
        }),
    )
    .await?
    {
        ResponseBody::WorkspaceConnect(response) => WorkspaceIdentity {
            id: workspace.clone(),
            name: response.identity.name,
            root_name: response.identity.root_name,
        },
        ResponseBody::Error(error) => return Err(error.code.as_str().to_owned()),
        _ => return Err("Workspace identityを取得できません".to_owned()),
    };
    let entries = fetch_tree(&connection, &api_workspace).await?;
    let replica = Rc::new(RefCell::new(Replica::new(
        workspace.clone(),
        entries,
        connection
            .session_id()
            .map(|session| SessionId::new(session.as_str())),
    )));
    if let Ok(ResponseBody::WorkbenchGet(snapshot)) = request(
        &connection,
        RequestBody::WorkbenchGet(WorkbenchGetRequest {
            workspace_id: api_workspace.clone(),
        }),
    )
    .await
        && let Some(state) = versioned_workbench(snapshot)
    {
        let _ = replica.borrow_mut().workbench.open(state);
    }
    let (commands, receiver) = mpsc::unbounded();
    let document_changes = Rc::new(RefCell::new(Vec::new()));
    let session_view_changes = Rc::new(RefCell::new(Vec::new()));
    let workbench_changes = Rc::new(RefCell::new(Vec::new()));
    BACKEND.with(|backend| {
        *backend.borrow_mut() = Some(BackendState {
            connection: connection.clone(),
            workspace: workspace.clone(),
            workspace_identity,
            host_name,
            host_id,
            can_switch,
            workspaces,
            replica: replica.clone(),
            commands: commands.clone(),
            document_changes: document_changes.clone(),
            session_view_changes: session_view_changes.clone(),
            workbench_changes: workbench_changes.clone(),
            extensions,
            extension_session: None,
            extensions_connected: true,
            can_manage_extensions,
        })
    });
    if can_read_extensions {
        wasm_bindgen_futures::spawn_local(refresh_extensions(connection.clone()));
    }
    wasm_bindgen_futures::spawn_local(pump(
        connection.clone(),
        receiver,
        replica.clone(),
        session_view_changes.clone(),
    ));
    if let Some(events) = events {
        wasm_bindgen_futures::spawn_local(event_pump(
            connection.clone(),
            events,
            replica.clone(),
            document_changes,
            session_view_changes,
            workbench_changes,
        ));
    }
    preload(&connection, &replica, &api_workspace).await?;
    // 購読は接続直後から始め、snapshot を現在のタブ構成へ適用できるようにする。
    resync_session_view();
    Ok(fresh_credential)
}
