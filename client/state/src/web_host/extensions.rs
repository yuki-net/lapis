//! Host の拡張宣言・管理操作と、古い接続からの終了通知の処理。

use std::rc::Rc;

use client_core::browser::BrowserConnection;
use protocol_wire::{
    HostExtensionsListRequest, HostExtensionsListResponse, RequestBody, ResponseBody,
};

use super::session::BACKEND;
use super::transport::request;

/// 現在の接続の宣言をこの UI の設定モデルへ登録する。
pub fn bind_extension_contributions(
    settings: &crate::SettingsSession,
) -> Result<crate::ExtensionContributionSession, String> {
    BACKEND.with(|backend| {
        let mut backend = backend.borrow_mut();
        let state = backend.as_mut().ok_or("Host に接続していません")?;
        let session = settings.extension_contributions();
        let generation = session.begin_reload();
        if let Err(error) = session.apply(generation, state.extensions.clone()) {
            web_sys::console::warn_1(&format!("拡張宣言を適用できません: {error}").into());
            session
                .apply(generation, HostExtensionsListResponse::default())
                .map_err(|e| e.to_string())?;
        }
        if let Some(previous) = state.extension_session.replace(session.clone()) {
            previous.disconnect();
        }
        Ok(session)
    })
}

/// 現在の接続に属する宣言を UI が購読するためのハンドル。
pub fn extension_contributions() -> Option<crate::ExtensionContributionSession> {
    BACKEND.with(|backend| {
        backend
            .borrow()
            .as_ref()
            .and_then(|state| state.extension_session.clone())
    })
}

/// 管理権限は現在接続中の credential に付与されたものだけを使う。
pub fn can_manage_extensions() -> bool {
    BACKEND.with(|backend| {
        backend
            .borrow()
            .as_ref()
            .is_some_and(|state| state.extensions_connected && state.can_manage_extensions)
    })
}

pub async fn set_extension_enabled(id: String, enabled: bool) -> Result<(), String> {
    let connection = BACKEND
        .with(|backend| {
            let backend = backend.borrow();
            let state = backend.as_ref().ok_or("Host に接続していません")?;
            if !state.extensions_connected || !state.can_manage_extensions {
                return Err("拡張の管理権限がありません");
            }
            Ok(state.connection.clone())
        })
        .map_err(str::to_owned)?;
    let response = request(
        &connection,
        RequestBody::HostExtensionSetEnabled(protocol_wire::HostExtensionSetEnabledRequest {
            id: id.clone(),
            enabled,
        }),
    )
    .await;
    let current = BACKEND.with(|backend| {
        backend.borrow().as_ref().is_some_and(|state| {
            state.extensions_connected && Rc::ptr_eq(&state.connection, &connection)
        })
    });
    crate::extension_management::validate_response(response, current, &id, enabled)
}

pub async fn extension_capabilities(
    id: String,
) -> Result<protocol_wire::HostExtensionCapabilitiesResponse, String> {
    let connection = BACKEND
        .with(|backend| {
            let backend = backend.borrow();
            let state = backend.as_ref().ok_or("Host に接続していません")?;
            if !state.extensions_connected {
                return Err("Host に接続していません");
            }
            Ok(state.connection.clone())
        })
        .map_err(str::to_owned)?;
    let response = request(
        &connection,
        RequestBody::HostExtensionCapabilities(protocol_wire::HostExtensionCapabilitiesRequest {
            id: id.clone(),
        }),
    )
    .await;
    let current = BACKEND.with(|backend| {
        backend.borrow().as_ref().is_some_and(|state| {
            state.extensions_connected && Rc::ptr_eq(&state.connection, &connection)
        })
    });
    crate::extension_management::validate_capabilities_response(response, current, &id)
}

pub async fn set_extension_capability(
    input: protocol_wire::HostExtensionSetCapabilityRequest,
) -> Result<(), String> {
    let connection = BACKEND
        .with(|backend| {
            let backend = backend.borrow();
            let state = backend.as_ref().ok_or("Host に接続していません")?;
            if !state.extensions_connected || !state.can_manage_extensions {
                return Err("拡張の管理権限がありません");
            }
            Ok(state.connection.clone())
        })
        .map_err(str::to_owned)?;
    let response = request(
        &connection,
        RequestBody::HostExtensionSetCapability(input.clone()),
    )
    .await;
    let current = BACKEND.with(|backend| {
        backend.borrow().as_ref().is_some_and(|state| {
            state.extensions_connected && Rc::ptr_eq(&state.connection, &connection)
        })
    });
    crate::extension_management::validate_capability_update_response(response, current, &input)
}

/// Host 全体の拡張操作。実際の認可は Host が行う。
pub async fn dispatch_extension(
    input: protocol_wire::HostExtensionDispatchRequest,
) -> Result<protocol_wire::HostExtensionDispatchResponse, String> {
    let connection = BACKEND
        .with(|backend| {
            let backend = backend.borrow();
            let state = backend.as_ref().ok_or("Host に接続していません")?;
            if !state.extensions_connected {
                return Err("Host に接続していません");
            }
            Ok(state.connection.clone())
        })
        .map_err(str::to_owned)?;
    let response = super::transport::request_dispatch(
        &connection,
        RequestBody::HostExtensionDispatch(input.clone()),
    )
    .await;
    let current = BACKEND.with(|backend| {
        backend.borrow().as_ref().is_some_and(|state| {
            state.extensions_connected && Rc::ptr_eq(&state.connection, &connection)
        })
    });
    crate::extension_management::validate_dispatch_response(response, current, &input)
}

/// 古い接続の終了通知で新しい接続を解除しない。
pub(super) fn disconnect_extensions(connection: &Rc<BrowserConnection>) {
    BACKEND.with(|backend| {
        let mut backend = backend.borrow_mut();
        if let Some(state) = backend.as_mut()
            && Rc::ptr_eq(&state.connection, connection)
        {
            state.extensions = HostExtensionsListResponse::default();
            state.extensions_connected = false;
            if let Some(session) = state.extension_session.take() {
                session.disconnect();
            }
        }
    });
}

/// 起動中や再起動後の worker 状態を反映する。接続が置換・切断されたら終了する。
pub(super) async fn refresh_extensions(connection: Rc<BrowserConnection>) {
    loop {
        gloo_timers::future::TimeoutFuture::new(2_000).await;
        let current = BACKEND.with(|backend| {
            backend.borrow().as_ref().is_some_and(|state| {
                state.extensions_connected && Rc::ptr_eq(&state.connection, &connection)
            })
        });
        if !current {
            break;
        }
        let Ok(ResponseBody::HostExtensions(response)) = request(
            &connection,
            RequestBody::HostExtensions(HostExtensionsListRequest::default()),
        )
        .await
        else {
            continue;
        };
        BACKEND.with(|backend| {
            let mut backend = backend.borrow_mut();
            let Some(state) = backend.as_mut() else {
                return;
            };
            if !state.extensions_connected
                || !Rc::ptr_eq(&state.connection, &connection)
                || state.extensions == response
            {
                return;
            }
            if let Some(session) = &state.extension_session {
                let generation = session.begin_reload();
                if let Err(error) = session.apply(generation, response.clone()) {
                    web_sys::console::warn_1(
                        &format!("Host の拡張宣言を適用できません: {error}").into(),
                    );
                    return;
                }
            }
            state.extensions = response;
        });
    }
}
