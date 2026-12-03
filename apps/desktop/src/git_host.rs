//! Git 拡張への接続。Desktop の Composition Root として、汎用の拡張 dispatch と
//! Workspace event 購読を Git 拡張の client 実装へ渡す。

use std::time::Duration;

use ext_git_contract::{GitError, GitErrorKind};
use ext_git_state::{GitEventStream, GitHost};
use host_app::BackendClient;
use protocol_wire::{HostExtensionDispatchRequest, WorkspaceId};

/// 本体の wire 契約を使わず、Git 拡張の v1 操作だけを呼ぶ。
pub(crate) struct DesktopGitHost {
    client: BackendClient,
    extension_id: String,
    allow_worktree_paths: bool,
}

impl DesktopGitHost {
    pub(crate) fn new(client: BackendClient, allow_worktree_paths: bool) -> Self {
        Self {
            client,
            extension_id: ext_git_state::GIT_EXTENSION_ID.to_owned(),
            allow_worktree_paths,
        }
    }
}

fn api_workspace(
    workspace: &protocol_types::editor_core::WorkspaceId,
) -> Result<WorkspaceId, String> {
    WorkspaceId::try_from(workspace).map_err(|error| error.to_string())
}

fn io_error(message: impl Into<String>) -> GitError {
    GitError::new(GitErrorKind::Io, message)
}

impl GitHost for DesktopGitHost {
    fn dispatch(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
        operation: &str,
        payload: String,
    ) -> Result<String, GitError> {
        let workspace = api_workspace(workspace).map_err(io_error)?;
        self.client
            .dispatch_extension(
                workspace,
                HostExtensionDispatchRequest {
                    id: self.extension_id.clone(),
                    operation: operation.to_owned(),
                    payload,
                },
            )
            .map(|response| response.result)
            .map_err(|error| io_error(error.to_string()))
    }

    fn subscribe(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
    ) -> Result<Box<dyn GitEventStream>, String> {
        let workspace = api_workspace(workspace)?;
        let receiver = self
            .client
            .subscribe_workspace(workspace)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(DesktopGitEvents { receiver }))
    }

    fn allows_worktree_paths(&self) -> bool {
        self.allow_worktree_paths
    }
}

struct DesktopGitEvents {
    receiver: host_runtime::BackendEventReceiver,
}

impl GitEventStream for DesktopGitEvents {
    fn recv_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<protocol_wire::EventEnvelope>, String> {
        match self.receiver.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("Git event stream disconnected".to_owned())
            }
        }
    }
}
