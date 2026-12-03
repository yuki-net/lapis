//! 実 git 拡張を汎用 dispatch / event 購読だけで呼ぶテスト用の接続。

use std::sync::Arc;
use std::time::Duration;

use host::BackendHost;

/// テスト用の Git 拡張接続。本体の wire 契約は使わず、汎用 dispatch と event 購読だけを使う。
struct TestGitHost {
    client: host::BackendClient,
}

impl git_state::GitHost for TestGitHost {
    fn dispatch(
        &self,
        workspace: &types::editor_core::WorkspaceId,
        operation: &str,
        payload: String,
    ) -> Result<String, git::GitError> {
        let workspace = wire::WorkspaceId::try_from(workspace)
            .map_err(|e| git::GitError::new(git::GitErrorKind::Io, e.to_string()))?;
        self.client
            .dispatch_extension(
                workspace,
                wire::HostExtensionDispatchRequest {
                    id: git_state::GIT_EXTENSION_ID.to_owned(),
                    operation: operation.to_owned(),
                    payload,
                },
            )
            .map(|response| response.result)
            .map_err(|error| git::GitError::new(git::GitErrorKind::Io, error.to_string()))
    }

    fn subscribe(
        &self,
        workspace: &types::editor_core::WorkspaceId,
    ) -> Result<Box<dyn git_state::GitEventStream>, String> {
        let workspace = wire::WorkspaceId::try_from(workspace).map_err(|e| e.to_string())?;
        let receiver = self
            .client
            .subscribe_workspace(workspace)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(TestGitEvents { receiver }))
    }
}

struct TestGitEvents {
    receiver: runtime::BackendEventReceiver,
}

impl git_state::GitEventStream for TestGitEvents {
    fn recv_timeout(&mut self, timeout: Duration) -> Result<Option<wire::EventEnvelope>, String> {
        match self.receiver.recv_timeout(timeout) {
            Ok(event) => Ok(Some(event)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("git event stream disconnected".to_owned())
            }
        }
    }
}

pub fn git_session(host: &BackendHost) -> git_state::GitSession {
    let client: host::BackendClient = host.clone().into();
    git_state::GitSession::new(Arc::new(git_state::ExtensionGit::new(
        git_state::GIT_EXTENSION_ID,
        Arc::new(TestGitHost { client }),
    )))
}
