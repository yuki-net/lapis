//! 拡張ディスパッチ経由の Git 接続。
//!
//! 本体の wire 契約は Git を知らない。Git 拡張の v1 操作を汎用
//! `host.extensions.dispatch` で呼び、状態変化は拡張の `extension.event` を
//! 購読して反映する。workspace root と workspace_id は Host が dispatch payload に
//! 付与するため、Client は相対 path と worktree ID だけを送る。

use std::time::Duration;

use ext_git_contract::{GitDiffSnapshot, GitError, GitErrorKind, GitSnapshot, WorktreeSnapshot};
use protocol_types::editor_core::{TaskId, WorkspaceId};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// 状態変化を購読するストリーム。実装はアプリの接続が持つ。
pub trait GitEventStream: Send {
    fn recv_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<protocol_wire::EventEnvelope>, String>;

    /// Host の連番とは独立した再取得要求。Web の同期 cache が初期化できたことを伝える。
    ///
    /// Host の event 連番を飛ばさないため、擬似 event ではなく購読の状態として返す。
    fn take_resync(&mut self) -> bool {
        false
    }
}

/// Git 拡張を呼ぶための接続。workspace ごとの dispatch と event 購読を提供する。
pub trait GitHost: Send + Sync {
    /// 失敗理由は `GitErrorKind` を保つ。Web のように同期 port で受けられない操作は
    /// `GitErrorKind::Unavailable` を返し、汎用の「未接続」文字列に潰さない。
    fn dispatch(
        &self,
        workspace: &WorkspaceId,
        operation: &str,
        payload: String,
    ) -> Result<String, GitError>;
    fn subscribe(&self, workspace: &WorkspaceId) -> Result<Box<dyn GitEventStream>, String>;
    /// Host の絶対 path を Client に返してよいか。Remote は許可しない。
    fn allows_worktree_paths(&self) -> bool {
        true
    }
}

/// 拡張が公開する operation 名。Web の同期 cache も同じ名前で呼ぶ。
pub const OP_REPOSITORIES: &str = "git.v1.repositories";
pub const OP_STATUS: &str = "git.v1.status";
pub const OP_DIFF: &str = "git.v1.diff";
pub const OP_ACTION: &str = "git.v1.action";
pub const OP_WORKTREES: &str = "git.v1.worktrees";
pub const OP_WORKTREE: &str = "git.v1.worktree";
pub const OP_CREATE_WORKTREE: &str = "git.v1.create_worktree";
pub const OP_IMPORT_FILE: &str = "git.v1.import_file";
pub const OP_DISCARD_WORKTREE: &str = "git.v1.discard_worktree";

pub const TOPIC_STATUS_CHANGED: &str = "git.status_changed";
pub const TOPIC_REPOSITORIES_CHANGED: &str = "git.repositories_changed";
pub const TOPIC_WORKTREES_CHANGED: &str = "git.worktrees_changed";

fn error(message: impl Into<String>) -> GitError {
    GitError::new(GitErrorKind::Io, message)
}

fn parse<T: DeserializeOwned>(value: &Value, field: &str) -> Result<T, GitError> {
    let value = value
        .get(field)
        .ok_or_else(|| error("Git 拡張の応答が不正です"))?;
    serde_json::from_value(value.clone()).map_err(|error| self::error(error.to_string()))
}

pub struct ExtensionGit {
    extension_id: String,
    host: std::sync::Arc<dyn GitHost>,
}

impl ExtensionGit {
    pub fn new(extension_id: impl Into<String>, host: std::sync::Arc<dyn GitHost>) -> Self {
        Self {
            extension_id: extension_id.into(),
            host,
        }
    }

    fn call(
        &self,
        workspace: &WorkspaceId,
        operation: &str,
        payload: Value,
    ) -> Result<Value, GitError> {
        let result = self
            .host
            .dispatch(workspace, operation, payload.to_string())?;
        serde_json::from_str(&result).map_err(|_| error("Git 拡張の応答が不正です"))
    }
}

impl ext_git_contract::GitConnection for ExtensionGit {
    fn subscribe(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Box<dyn ext_git_contract::GitSubscription>, GitError> {
        let stream = self.host.subscribe(workspace).map_err(error)?;
        Ok(Box::new(ExtensionGitSubscription {
            stream,
            extension_id: self.extension_id.clone(),
            initial: true,
            watermark: None,
        }))
    }

    fn repositories(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Vec<ext_git_contract::GitRepositorySnapshot>, GitError> {
        let value = self.call(workspace, OP_REPOSITORIES, json!({}))?;
        parse(&value, "repositories")
    }

    fn repository_status(
        &self,
        workspace: &WorkspaceId,
        repository_id: &str,
    ) -> Result<GitSnapshot, GitError> {
        let value = self.call(
            workspace,
            OP_STATUS,
            json!({ "repository_id": repository_id }),
        )?;
        parse(&value, "snapshot")
    }

    fn repository_action(
        &self,
        workspace: &WorkspaceId,
        repository_id: &str,
        request: ext_git_contract::GitActionRequest,
    ) -> Result<ext_git_contract::GitActionResult, GitError> {
        let value = self.call(
            workspace,
            OP_ACTION,
            json!({ "repository_id": repository_id, "request": request }),
        )?;
        parse(&value, "result")
    }

    fn open_worktree(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
    ) -> Result<std::path::PathBuf, GitError> {
        if !self.host.allows_worktree_paths() {
            return Err(error("Worktreeの作業環境切替に対応していません"));
        }
        let value = self.call(
            workspace,
            OP_WORKTREE,
            json!({ "worktree_id": worktree.as_str() }),
        )?;
        let tree: ext_git_contract::TaskWorktree = parse(&value, "worktree")?;
        if tree.state == ext_git_contract::WorktreeState::Discarded {
            return Err(error("Worktreeは削除されています"));
        }
        Ok(tree.path)
    }

    fn execute(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
        request: ext_git_contract::GitActionRequest,
    ) -> Result<ext_git_contract::GitActionResult, GitError> {
        let value = self.call(
            workspace,
            OP_ACTION,
            json!({ "worktree_id": worktree.map(TaskId::as_str), "request": request }),
        )?;
        parse(&value, "result")
    }

    fn status(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
    ) -> Result<GitSnapshot, GitError> {
        let value = self.call(
            workspace,
            OP_STATUS,
            json!({ "worktree_id": worktree.map(TaskId::as_str) }),
        )?;
        parse(&value, "snapshot")
    }

    fn diff(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
        path: &str,
    ) -> Result<GitDiffSnapshot, GitError> {
        let value = self.call(
            workspace,
            OP_DIFF,
            json!({ "worktree_id": worktree.map(TaskId::as_str), "path": path }),
        )?;
        parse(&value, "diff")
    }

    fn worktrees(&self, workspace: &WorkspaceId) -> Result<Vec<WorktreeSnapshot>, GitError> {
        let value = self.call(workspace, OP_WORKTREES, json!({}))?;
        parse(&value, "worktrees")
    }

    fn create_worktree(&self, workspace: &WorkspaceId) -> Result<WorktreeSnapshot, GitError> {
        let value = self.call(workspace, OP_CREATE_WORKTREE, json!({}))?;
        parse(&value, "worktree")
    }

    fn import_file(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
        path: &str,
    ) -> Result<WorktreeSnapshot, GitError> {
        let value = self.call(
            workspace,
            OP_IMPORT_FILE,
            json!({ "worktree_id": worktree.as_str(), "path": path }),
        )?;
        parse(&value, "worktree")
    }

    fn discard_worktree(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
    ) -> Result<WorktreeSnapshot, GitError> {
        let value = self.call(
            workspace,
            OP_DISCARD_WORKTREE,
            json!({ "worktree_id": worktree.as_str() }),
        )?;
        parse(&value, "worktree")
    }
}

struct ExtensionGitSubscription {
    stream: Box<dyn GitEventStream>,
    extension_id: String,
    initial: bool,
    watermark: Option<u64>,
}

impl ext_git_contract::GitSubscription for ExtensionGitSubscription {
    fn recv_timeout(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<ext_git_contract::GitUpdate>, GitError> {
        if self.initial {
            self.initial = false;
            // 再購読時は必ず最新 status を取り直す。拡張の再起動で revision が
            // 振り直されても、古い watermark に阻まれない。
            return Ok(Some(ext_git_contract::GitUpdate::Snapshot(Vec::new())));
        }
        if self.stream.take_resync() {
            // Host の連番を消費しない再取得要求。cache の初期化完了を UI へ伝える。
            return Ok(Some(ext_git_contract::GitUpdate::Snapshot(Vec::new())));
        }
        let deadline = web_time::Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(web_time::Instant::now());
            let event = match self.stream.recv_timeout(remaining).map_err(error)? {
                Some(event) => event,
                None => return Ok(None),
            };
            let sequence = event.event_sequence.value();
            if self.watermark.is_some_and(|current| sequence <= current) {
                continue;
            }
            if let Some(current) = self.watermark
                && sequence != current.saturating_add(1)
            {
                return Err(error("Git event gap"));
            }
            self.watermark = Some(sequence);
            match event.body {
                protocol_wire::EventBody::ExtensionEvent {
                    extension_id,
                    topic,
                    payload,
                    ..
                } if extension_id == self.extension_id => match topic.as_str() {
                    TOPIC_STATUS_CHANGED => {
                        let repository = serde_json::from_value(payload.into_value())
                            .map_err(|_| error("Git 拡張の status が不正です"))?;
                        return Ok(Some(ext_git_contract::GitUpdate::Changed(repository)));
                    }
                    TOPIC_REPOSITORIES_CHANGED => {
                        return Ok(Some(ext_git_contract::GitUpdate::RepositoriesChanged));
                    }
                    TOPIC_WORKTREES_CHANGED => {
                        return Ok(Some(ext_git_contract::GitUpdate::WorktreesChanged));
                    }
                    _ => {}
                },
                protocol_wire::EventBody::SnapshotRequired { .. } => {
                    return Err(error("Git snapshot required"));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
