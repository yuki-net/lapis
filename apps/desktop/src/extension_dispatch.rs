//! 拡張 dispatch への Desktop の接続。
//!
//! 本体の wire 契約は拡張の操作名を知らない。Composition Root は認証済み接続を
//! 汎用の dispatch port として渡すだけにする。

use std::time::Duration;

use client_state::{ExtensionDispatch, ExtensionDispatchError, ExtensionEventStream};
use host_app::BackendClient;
use protocol_wire::{HostExtensionDispatchRequest, WorkspaceId};

pub(crate) struct DesktopExtensionDispatch {
    client: BackendClient,
    allow_host_paths: bool,
}

impl DesktopExtensionDispatch {
    pub(crate) fn new(client: BackendClient, allow_host_paths: bool) -> Self {
        Self {
            client,
            allow_host_paths,
        }
    }
}

fn api_workspace(
    workspace: &protocol_types::editor_core::WorkspaceId,
) -> Result<WorkspaceId, String> {
    WorkspaceId::try_from(workspace).map_err(|error| error.to_string())
}

impl ExtensionDispatch for DesktopExtensionDispatch {
    fn dispatch(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
        extension: &str,
        operation: &str,
        payload: String,
    ) -> Result<String, ExtensionDispatchError> {
        let workspace = api_workspace(workspace).map_err(ExtensionDispatchError::failed)?;
        self.client
            .dispatch_extension(
                workspace,
                HostExtensionDispatchRequest {
                    id: extension.to_owned(),
                    operation: operation.to_owned(),
                    payload,
                },
            )
            .map(|response| response.result)
            .map_err(|error| ExtensionDispatchError::failed(error.to_string()))
    }

    fn subscribe(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
        _: &str,
    ) -> Result<Box<dyn ExtensionEventStream>, String> {
        let workspace = api_workspace(workspace)?;
        let receiver = self
            .client
            .subscribe_workspace(workspace)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(DesktopExtensionEvents { receiver }))
    }

    fn allows_host_paths(&self) -> bool {
        self.allow_host_paths
    }
}

struct DesktopExtensionEvents {
    receiver: host_runtime::BackendEventReceiver,
}

impl ExtensionEventStream for DesktopExtensionEvents {
    fn recv_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<protocol_wire::EventEnvelope>, String> {
        match self.receiver.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("拡張の event 購読が切断されました".to_owned())
            }
        }
    }
}
