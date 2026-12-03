//! Host の検索要求を、Web の非同期接続から呼び出す。

use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use client_core::AsyncHostConnection;
use protocol_types::workspace::{SearchError, SearchHit};
use protocol_wire::{RequestBody, ResponseBody, WorkspaceSearchRequest};

use super::session::{BACKEND, api_workspace};

/// Host に Workspace 検索を要求する。結果は Workspace 相対 path で返す。
pub(super) async fn search(
    query: &str,
    cancelled: &AtomicBool,
) -> Result<Vec<SearchHit>, SearchError> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(cancelled_error());
    }
    if window_offline() {
        return Err(SearchError::offline("ブラウザーがオフラインです"));
    }
    let (connection, workspace) = BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend
            .as_ref()
            .ok_or_else(|| SearchError::disconnected("Host に接続していません"))?;
        Ok::<_, SearchError>((state.connection.clone(), api_workspace(&state.workspace)))
    })?;
    let response = AsyncHostConnection::request(
        connection.as_ref(),
        RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id: workspace,
            query: query.to_owned(),
        }),
    )
    .await
    .map_err(|_| SearchError::disconnected("Host との接続が切れました"))?;
    if cancelled.load(Ordering::Relaxed) {
        return Err(cancelled_error());
    }
    match response {
        ResponseBody::WorkspaceSearch(response) => Ok(response
            .hits
            .into_iter()
            .map(|hit| SearchHit {
                path: PathBuf::from(hit.path.as_str()),
                line: hit.line as usize,
                utf8_column: hit.utf8_column as usize,
                preview: hit.preview,
            })
            .collect()),
        ResponseBody::Error(error) => Err(protocol_error(error)),
        _ => Err(SearchError::new("検索応答が不正です")),
    }
}

fn cancelled_error() -> SearchError {
    SearchError::cancelled("検索をキャンセルしました")
}

fn window_offline() -> bool {
    web_sys::window().is_some_and(|window| !window.navigator().on_line())
}

fn protocol_error(error: protocol_wire::ProtocolError) -> SearchError {
    match error.code.as_str() {
        protocol_wire::FORBIDDEN => {
            SearchError::permission_denied("Workspace の読み取り権限がありません")
        }
        protocol_wire::UNSUPPORTED => SearchError::unsupported("Host が検索に対応していません"),
        protocol_wire::UNAUTHORIZED
        | protocol_wire::CREDENTIAL_EXPIRED
        | protocol_wire::WORKSPACE_UNAVAILABLE => {
            SearchError::disconnected("Host に接続していません")
        }
        code => SearchError::new(format!("検索に失敗しました ({code})")),
    }
}
