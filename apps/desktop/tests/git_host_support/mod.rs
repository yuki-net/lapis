//! 実 git 拡張を汎用 dispatch / event 購読だけで呼ぶテスト用の接続。
//!
//! 本体の crate は拡張の型を参照しないため、この module も拡張の公開操作名と
//! 汎用 port だけを使う。

pub(crate) mod package;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use client_state::{ExtensionDispatch, ExtensionDispatchError, ExtensionEventStream};
use host_app::BackendHost;
use protocol_types::editor_core::{TaskId, WorkspaceId};

/// テスト用の拡張接続。本体の wire 契約は使わず、汎用 dispatch と event 購読だけを使う。
pub(crate) struct TestExtensionDispatch {
    client: host_app::BackendClient,
}

impl ExtensionDispatch for TestExtensionDispatch {
    fn dispatch(
        &self,
        workspace: &WorkspaceId,
        extension: &str,
        operation: &str,
        payload: String,
    ) -> Result<String, ExtensionDispatchError> {
        let workspace = protocol_wire::WorkspaceId::try_from(workspace)
            .map_err(|error| ExtensionDispatchError::failed(error.to_string()))?;
        self.client
            .dispatch_extension(
                workspace,
                protocol_wire::HostExtensionDispatchRequest {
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
        workspace: &WorkspaceId,
        _: &str,
    ) -> Result<Box<dyn ExtensionEventStream>, String> {
        let workspace =
            protocol_wire::WorkspaceId::try_from(workspace).map_err(|error| error.to_string())?;
        let receiver = self
            .client
            .subscribe_workspace(workspace)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(TestExtensionEvents { receiver }))
    }
}

struct TestExtensionEvents {
    receiver: host_runtime::BackendEventReceiver,
}

impl ExtensionEventStream for TestExtensionEvents {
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

/// Git 拡張を組み立て、Worktree の作成・一覧と作業環境の port を提供する。
pub(crate) struct TestGit {
    dispatch: Arc<dyn ExtensionDispatch>,
    environments: Arc<dyn client_state::WorktreeEnvironments>,
}

impl TestGit {
    pub(crate) fn new(host: &BackendHost) -> Self {
        let client: host_app::BackendClient = host.clone().into();
        let dispatch: Arc<dyn ExtensionDispatch> = Arc::new(TestExtensionDispatch { client });
        let environments = app_extensions::git(dispatch.clone())
            .worktree_environments()
            .expect("Git 拡張は Worktree の作業環境を提供する");
        Self {
            dispatch,
            environments,
        }
    }

    pub(crate) fn environments(&self) -> Arc<dyn client_state::WorktreeEnvironments> {
        self.environments.clone()
    }

    fn call(
        &self,
        workspace: &WorkspaceId,
        operation: &str,
        payload: serde_json::Value,
    ) -> serde_json::Value {
        let result = self
            .dispatch
            .dispatch(workspace, "snowfairy.git", operation, payload.to_string())
            .expect("Git 拡張の dispatch");
        serde_json::from_str(&result).expect("Git 拡張の応答")
    }

    pub(crate) fn create_worktree(&self, workspace: &WorkspaceId) -> TaskId {
        let value = self.call(workspace, "git.v1.create_worktree", serde_json::json!({}));
        TaskId::new(
            value["worktree"]["worktree_id"]
                .as_str()
                .expect("worktree id"),
        )
    }

    pub(crate) fn worktrees(&self, workspace: &WorkspaceId) -> Vec<TaskId> {
        let value = self.call(workspace, "git.v1.worktrees", serde_json::json!({}));
        value["worktrees"]
            .as_array()
            .expect("worktree list")
            .iter()
            .map(|worktree| TaskId::new(worktree["worktree_id"].as_str().expect("worktree id")))
            .collect()
    }

    pub(crate) fn open_worktree(&self, workspace: &WorkspaceId, tree: &TaskId) -> PathBuf {
        self.environments
            .open_worktree(workspace, tree)
            .expect("Worktree の作業環境")
    }
}
