//! 拡張ディスパッチ経由の Git 接続。
//!
//! 本体の wire 契約は Git を知らない。Git 拡張の v1 操作を汎用
//! `host.extensions.dispatch` で呼び、状態変化は拡張の `extension.event` を
//! 購読して反映する。workspace root と workspace_id は Host が dispatch payload に
//! 付与するため、Client は相対 path と worktree ID だけを送る。

use std::time::Duration;

use ext_git_contract::{GitDiffSnapshot, GitError, GitErrorKind, GitSnapshot, WorktreeSnapshot};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use protocol_types::editor_core::{TaskId, WorkspaceId};

/// 状態変化を購読するストリーム。実装はアプリの接続が持つ。
pub trait GitEventStream: Send {
    fn recv_timeout(&mut self, timeout: Duration) -> Result<Option<protocol_wire::EventEnvelope>, String>;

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
    fn recv_timeout(&mut self, timeout: Duration) -> Result<Option<ext_git_contract::GitUpdate>, GitError> {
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
mod tests {
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    use ext_git_contract::GitConnection as _;
    use protocol_wire::{EventEnvelope, EventSequence, WorkspaceId};

    use super::*;

    struct FakeHost {
        calls: Mutex<Vec<(String, String)>>,
        events: Mutex<VecDeque<EventEnvelope>>,
    }

    impl FakeHost {
        fn new(events: Vec<EventEnvelope>) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                events: Mutex::new(events.into()),
            }
        }
    }

    /// 拡張が返す WorktreeSnapshot。Client は TaskWorktree ではなくこちらを読む。
    fn worktree_json() -> serde_json::Value {
        serde_json::json!({
            "workspace_id": "workspace-1",
            "worktree_id": "task-1",
            "base_commit": "abc",
            "state": "active",
            "conflict": null,
        })
    }

    impl GitHost for FakeHost {
        fn dispatch(
            &self,
            _: &protocol_types::editor_core::WorkspaceId,
            operation: &str,
            payload: String,
        ) -> Result<String, GitError> {
            self.calls
                .lock()
                .unwrap()
                .push((operation.to_owned(), payload));
            let result = match operation {
                OP_REPOSITORIES => {
                    serde_json::json!({"repositories": [{"id": "root", "path": null}]})
                }
                OP_STATUS => serde_json::json!({"snapshot": {
                    "workspace_id": "workspace-1",
                    "worktree_id": null,
                    "revision": 1,
                    "branch": "main",
                    "head": "abc",
                    "files": [],
                }}),
                OP_WORKTREES => serde_json::json!({"worktrees": [worktree_json()]}),
                OP_CREATE_WORKTREE | OP_IMPORT_FILE | OP_DISCARD_WORKTREE => {
                    serde_json::json!({"worktree": worktree_json()})
                }
                _ => serde_json::json!({}),
            };
            Ok(result.to_string())
        }

        fn subscribe(
            &self,
            _: &protocol_types::editor_core::WorkspaceId,
        ) -> Result<Box<dyn GitEventStream>, String> {
            Ok(Box::new(FakeStream {
                events: std::mem::take(&mut *self.events.lock().unwrap()),
            }))
        }
    }

    struct FakeStream {
        events: VecDeque<EventEnvelope>,
    }

    impl GitEventStream for FakeStream {
        fn recv_timeout(&mut self, _: Duration) -> Result<Option<EventEnvelope>, String> {
            Ok(self.events.pop_front())
        }
    }

    fn event(sequence: u64, workspace: &WorkspaceId, topic: &str) -> EventEnvelope {
        EventEnvelope {
            event_sequence: EventSequence::new(sequence),
            body: protocol_wire::EventBody::ExtensionEvent {
                workspace_id: workspace.clone(),
                extension_id: "lapis.git".into(),
                topic: topic.into(),
                payload: protocol_wire::ExtensionEventPayload::try_new(serde_json::json!({
                    "repository_id": "root",
                    "status": {
                        "workspace_id": "workspace-1",
                        "worktree_id": null,
                        "revision": 1,
                        "branch": "main",
                        "head": "abc",
                        "files": [],
                    },
                }))
                .unwrap(),
            },
        }
    }

    #[test]
    fn operations_send_only_relative_fields_and_parse_results() {
        let workspace = protocol_types::editor_core::WorkspaceId::new("workspace-1");
        let host = Arc::new(FakeHost::new(Vec::new()));
        let git = ExtensionGit::new("lapis.git", host.clone());
        assert_eq!(git.repositories(&workspace).unwrap().len(), 1);
        let status = git
            .status(&workspace, Some(&TaskId::new("task-1")))
            .unwrap();
        assert_eq!(status.branch, "main");
        let calls = host.calls.lock().unwrap();
        assert_eq!(calls[0].0, OP_REPOSITORIES);
        assert_eq!(calls[0].1, "{}");
        assert_eq!(calls[1].0, OP_STATUS);
        assert!(calls[1].1.contains("task-1"));
        assert!(!calls[1].1.contains("root"));
    }

    #[test]
    fn worktree_operations_parse_client_snapshots() {
        let workspace = protocol_types::editor_core::WorkspaceId::new("workspace-1");
        let host = Arc::new(FakeHost::new(Vec::new()));
        let git = ExtensionGit::new("lapis.git", host.clone());
        let listed = git.worktrees(&workspace).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].worktree_id, TaskId::new("task-1"));
        assert_eq!(
            git.create_worktree(&workspace).unwrap().worktree_id,
            TaskId::new("task-1")
        );
        assert_eq!(
            git.import_file(&workspace, &TaskId::new("task-1"), "note.txt")
                .unwrap()
                .worktree_id,
            TaskId::new("task-1")
        );
        assert_eq!(
            git.discard_worktree(&workspace, &TaskId::new("task-1"))
                .unwrap()
                .worktree_id,
            TaskId::new("task-1")
        );
        // create/import/discard の payload に Host の root は含めない。
        let calls = host.calls.lock().unwrap();
        for (operation, payload) in calls.iter() {
            if matches!(
                operation.as_str(),
                OP_WORKTREES | OP_CREATE_WORKTREE | OP_IMPORT_FILE | OP_DISCARD_WORKTREE
            ) {
                assert!(!payload.contains("root"), "{operation}: {payload}");
            }
        }
    }

    #[test]
    fn subscription_detects_gaps_and_ignores_stale_events() {
        let workspace = protocol_types::editor_core::WorkspaceId::new("workspace-1");
        let api_workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let host = FakeHost::new(vec![
            event(1, &api_workspace, TOPIC_STATUS_CHANGED),
            event(3, &api_workspace, TOPIC_STATUS_CHANGED),
        ]);
        let git = ExtensionGit::new("lapis.git", Arc::new(host));
        let mut subscription = git.subscribe(&workspace).unwrap();
        assert!(matches!(
            ext_git_contract::GitSubscription::recv_timeout(&mut *subscription, Duration::from_millis(1))
                .unwrap(),
            Some(ext_git_contract::GitUpdate::Snapshot(items)) if items.is_empty()
        ));
        assert!(matches!(
            ext_git_contract::GitSubscription::recv_timeout(&mut *subscription, Duration::from_millis(1))
                .unwrap(),
            Some(ext_git_contract::GitUpdate::Changed(_))
        ));
        assert!(
            ext_git_contract::GitSubscription::recv_timeout(&mut *subscription, Duration::from_millis(1))
                .is_err()
        );
    }
}
