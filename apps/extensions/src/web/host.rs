//! Web の Git 接続。Desktop と同じ拡張操作を Host 接続で満たす。
//!
//! 同期 port は `bridge` の cache が返し、dispatch と event 購読は認証済みの
//! Host 接続をそのまま使う。

use std::{cell::RefCell, rc::Rc};

use client_state::web_host;
use client_ui::composition::ClientExtension;
use futures_channel::mpsc;
use protocol_types::editor_core::WorkspaceId;
use protocol_wire::{EventEnvelope, HostExtensionDispatchRequest};

use super::bridge::{BoxFuture, WebGitBridge, WebGitEvents, WebGitStream, WebGitWire};

thread_local! {
    static BRIDGE: RefCell<Option<Rc<WebGitBridge>>> = const { RefCell::new(None) };
}

/// ブラウザーの Git 接続。Window ごとに 1 度作り直す。
pub fn web_git() -> Box<dyn ClientExtension> {
    crate::git::git(std::sync::Arc::new(WebGitHost))
}

struct ClientWire;

impl WebGitWire for ClientWire {
    fn dispatch<'a>(
        &'a self,
        operation: &'a str,
        payload: String,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let response = web_host::dispatch_extension(HostExtensionDispatchRequest {
                id: ext_git_state::GIT_EXTENSION_ID.to_owned(),
                operation: operation.to_owned(),
                payload,
            })
            .await
            .map_err(|error| host_error_message(&error))?;
            Ok(response.result)
        })
    }
}

fn host_error_message(error: &str) -> String {
    match error {
        protocol_wire::FORBIDDEN => "この接続には Git の読み取り権限がありません".to_owned(),
        protocol_wire::NOT_FOUND => "Git 拡張が見つかりません".to_owned(),
        protocol_wire::UNSUPPORTED => "この Host は Git 拡張に対応していません".to_owned(),
        other => other.to_owned(),
    }
}

struct ClientEvents {
    events: mpsc::UnboundedReceiver<EventEnvelope>,
}

impl WebGitEvents for ClientEvents {
    fn next_event<'a>(&'a mut self) -> BoxFuture<'a, Option<EventEnvelope>> {
        Box::pin(async move { futures_util::StreamExt::next(&mut self.events).await })
    }
}

/// `DesktopServices` へ渡す Web の Git 接続。
#[derive(Clone, Copy)]
pub(crate) struct WebGitHost;

/// 接続済み Host の Git cache を用意し、先読みを開始する。
fn ensure_bridge(workspace: &WorkspaceId) -> Result<Rc<WebGitBridge>, String> {
    let active = web_host::connection_info().map(|info| info.workspace_id);
    if active.as_deref() != Some(workspace.as_str()) {
        return Err("Workspace が切り替わりました".to_owned());
    }
    let bridge = BRIDGE.with(|current| {
        if let Some(bridge) = current.borrow().as_ref() {
            return bridge.clone();
        }
        let bridge = WebGitBridge::new(Rc::new(ClientWire));
        *current.borrow_mut() = Some(bridge.clone());
        bridge
    });
    bridge.bind_connection(web_host::connection_generation());
    bridge.bind_workspace(workspace);
    if bridge.start_pump() {
        let Some(host_events) = web_host::extension_events() else {
            bridge.stop_pump();
            return Err("Host に接続していません".to_owned());
        };
        wasm_bindgen_futures::spawn_local(bridge.clone().run(ClientEvents {
            events: host_events,
        }));
    }
    Ok(bridge)
}

impl client_state::ExtensionDispatch for WebGitHost {
    fn dispatch(
        &self,
        workspace: &WorkspaceId,
        _: &str,
        operation: &str,
        payload: String,
    ) -> Result<String, client_state::ExtensionDispatchError> {
        ensure_bridge(workspace)
            .map_err(client_state::ExtensionDispatchError::unavailable)?
            .dispatch(operation, &payload)
            .map_err(|error| match error.kind() {
                ext_git_contract::GitErrorKind::Unavailable => {
                    client_state::ExtensionDispatchError::unavailable(error.to_string())
                }
                _ => client_state::ExtensionDispatchError::failed(error.to_string()),
            })
    }

    fn subscribe(
        &self,
        workspace: &WorkspaceId,
        _: &str,
    ) -> Result<Box<dyn client_state::ExtensionEventStream>, String> {
        let bridge = ensure_bridge(workspace)?;
        let (events, resync) = bridge.subscribe();
        Ok(Box::new(WebGitStream::new(events, resync)))
    }

    fn allows_host_paths(&self) -> bool {
        false
    }
}
