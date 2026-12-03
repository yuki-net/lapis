//! 実 git 拡張を汎用 dispatch / event 購読だけで呼ぶテスト用の接続。

use std::sync::Arc;
use std::time::Duration;

use host_app::BackendHost;

/// テスト用の Git 拡張接続。本体の wire 契約は使わず、汎用 dispatch と event 購読だけを使う。
struct TestGitHost {
    client: host_app::BackendClient,
}

impl ext_git_state::GitHost for TestGitHost {
    fn dispatch(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
        operation: &str,
        payload: String,
    ) -> Result<String, ext_git_contract::GitError> {
        let workspace = protocol_wire::WorkspaceId::try_from(workspace).map_err(|e| {
            ext_git_contract::GitError::new(ext_git_contract::GitErrorKind::Io, e.to_string())
        })?;
        self.client
            .dispatch_extension(
                workspace,
                protocol_wire::HostExtensionDispatchRequest {
                    id: ext_git_state::GIT_EXTENSION_ID.to_owned(),
                    operation: operation.to_owned(),
                    payload,
                },
            )
            .map(|response| response.result)
            .map_err(|error| {
                ext_git_contract::GitError::new(
                    ext_git_contract::GitErrorKind::Io,
                    error.to_string(),
                )
            })
    }

    fn subscribe(
        &self,
        workspace: &protocol_types::editor_core::WorkspaceId,
    ) -> Result<Box<dyn ext_git_state::GitEventStream>, String> {
        let workspace =
            protocol_wire::WorkspaceId::try_from(workspace).map_err(|e| e.to_string())?;
        let receiver = self
            .client
            .subscribe_workspace(workspace)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(TestGitEvents { receiver }))
    }
}

struct TestGitEvents {
    receiver: host_runtime::BackendEventReceiver,
}

impl ext_git_state::GitEventStream for TestGitEvents {
    fn recv_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<protocol_wire::EventEnvelope>, String> {
        match self.receiver.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("git event stream disconnected".to_owned())
            }
        }
    }
}

pub fn git_session(host: &BackendHost) -> ext_git_state::GitSession {
    let client: host_app::BackendClient = host.clone().into();
    ext_git_state::GitSession::new(Arc::new(ext_git_state::ExtensionGit::new(
        ext_git_state::GIT_EXTENSION_ID,
        Arc::new(TestGitHost { client }),
    )))
}
