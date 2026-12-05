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

impl client_state::ExtensionDispatch for FakeHost {
    fn dispatch(
        &self,
        _: &protocol_types::editor_core::WorkspaceId,
        _: &str,
        operation: &str,
        payload: String,
    ) -> Result<String, client_state::ExtensionDispatchError> {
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
        _: &str,
    ) -> Result<Box<dyn client_state::ExtensionEventStream>, String> {
        Ok(Box::new(FakeStream {
            events: std::mem::take(&mut *self.events.lock().unwrap()),
        }))
    }
}

struct FakeStream {
    events: VecDeque<EventEnvelope>,
}

impl client_state::ExtensionEventStream for FakeStream {
    fn recv_timeout(&mut self, _: Duration) -> Result<Option<EventEnvelope>, String> {
        Ok(self.events.pop_front())
    }
}

fn event(sequence: u64, workspace: &WorkspaceId, topic: &str) -> EventEnvelope {
    EventEnvelope {
        event_sequence: EventSequence::new(sequence),
        body: protocol_wire::EventBody::ExtensionEvent {
            workspace_id: workspace.clone(),
            extension_id: "snowfairy.git".into(),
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
    let git = ExtensionGit::new("snowfairy.git", host.clone());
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
    let git = ExtensionGit::new("snowfairy.git", host.clone());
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
    let git = ExtensionGit::new("snowfairy.git", Arc::new(host));
    let mut subscription = git.subscribe(&workspace).unwrap();
    assert!(matches!(
        ext_git_contract::GitSubscription::recv_timeout(&mut *subscription, Duration::from_millis(1))
            .unwrap(),
        Some(ext_git_contract::GitUpdate::Snapshot(items)) if items.is_empty()
    ));
    assert!(matches!(
        ext_git_contract::GitSubscription::recv_timeout(
            &mut *subscription,
            Duration::from_millis(1)
        )
        .unwrap(),
        Some(ext_git_contract::GitUpdate::Changed(_))
    ));
    assert!(
        ext_git_contract::GitSubscription::recv_timeout(
            &mut *subscription,
            Duration::from_millis(1)
        )
        .is_err()
    );
}
