//! cache・dispatch・event 取り込みの回帰テスト。

use std::sync::Mutex;

use futures_util::FutureExt;
use protocol_wire::{EventSequence, ExtensionEventPayload};

use super::*;

/// テスト用の queue。Host の連番をそのまま渡す。
struct QueueEvents {
    events: std::collections::VecDeque<EventEnvelope>,
}

impl QueueEvents {
    fn new(events: Vec<EventEnvelope>) -> Self {
        Self {
            events: events.into(),
        }
    }
}

impl WebGitEvents for QueueEvents {
    fn next_event<'a>(&'a mut self) -> BoxFuture<'a, Option<EventEnvelope>> {
        Box::pin(async move { self.events.pop_front() })
    }
}

struct FakeWire {
    responses: Mutex<HashMap<String, Value>>,
    calls: Mutex<Vec<String>>,
}

impl FakeWire {
    fn new(responses: Vec<(&str, Value)>) -> Self {
        Self {
            responses: Mutex::new(
                responses
                    .into_iter()
                    .map(|(operation, value)| (operation.to_owned(), value))
                    .collect(),
            ),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl WebGitWire for FakeWire {
    fn dispatch<'a>(
        &'a self,
        operation: &'a str,
        payload: String,
    ) -> BoxFuture<'a, Result<String, String>> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("{operation} {payload}"));
        let response = self
            .responses
            .lock()
            .unwrap()
            .get(operation)
            .cloned()
            .unwrap_or_else(|| json!({}));
        Box::pin(async move { Ok(response.to_string()) })
    }
}

fn workspace() -> WorkspaceId {
    WorkspaceId::new("workspace-1")
}

fn status_event(sequence: u64, revision: u64) -> EventEnvelope {
    EventEnvelope {
        event_sequence: EventSequence::new(sequence),
        body: EventBody::ExtensionEvent {
            workspace_id: protocol_wire::WorkspaceId::try_new("workspace-1").unwrap(),
            extension_id: ext_git_state::GIT_EXTENSION_ID.to_owned(),
            topic: ext_git_state::TOPIC_STATUS_CHANGED.to_owned(),
            payload: ExtensionEventPayload::try_new(json!({
                "repository_id": "root",
                "status": {
                    "workspace_id": "workspace-1",
                    "worktree_id": null,
                    "revision": revision,
                    "branch": "main",
                    "head": "abc",
                    "files": [{
                        "path": "note.txt",
                        "old_path": null,
                        "kind": "modified",
                        "staged": false,
                    }],
                },
            }))
            .unwrap(),
        },
    }
}

fn bridge_with_status() -> Rc<WebGitBridge> {
    let wire = Rc::new(FakeWire::new(vec![
        (
            ext_git_state::OP_REPOSITORIES,
            json!({ "repositories": [{ "id": "root", "path": null }] }),
        ),
        (
            ext_git_state::OP_STATUS,
            json!({ "snapshot": {
                "workspace_id": "workspace-1",
                "worktree_id": null,
                "revision": 1,
                "branch": "main",
                "head": "abc",
                "files": [{
                    "path": "note.txt",
                    "old_path": null,
                    "kind": "modified",
                    "staged": false,
                }],
            }}),
        ),
        (
            ext_git_state::OP_ACTION,
            json!({ "result": {
                "output": "* main abc",
                "diff": {
                    "path": "note.txt",
                    "additions": 1,
                    "deletions": 0,
                    "patch": "@@ -0,0 +1 @@\n+hello\n",
                    "binary": false,
                },
                "stashes": [],
            }}),
        ),
        (ext_git_state::OP_WORKTREES, json!({ "worktrees": [] })),
    ]));
    let bridge = WebGitBridge::new(wire);
    assert!(bridge.bind_workspace(&workspace()));
    bridge
}

#[test]
fn dispatch_reads_cached_status_diff_and_branches() {
    let bridge = bridge_with_status();
    let generation = bridge.generation();
    bridge.prefetch(generation).now_or_never().unwrap();
    let status = bridge
        .dispatch(ext_git_state::OP_STATUS, r#"{"repository_id":"root"}"#)
        .unwrap();
    assert!(status.contains("\"branch\":\"main\""));
    let diff = bridge
            .dispatch(
                ext_git_state::OP_ACTION,
                r#"{"repository_id":"root","request":{"action":{"action":"diff","path":"note.txt","staged":false},"expected_head":null}}"#,
            )
            .unwrap();
    assert!(diff.contains("+hello"));
    let branches = bridge
            .dispatch(
                ext_git_state::OP_ACTION,
                r#"{"repository_id":"root","request":{"action":{"action":"branches"},"expected_head":null}}"#,
            )
            .unwrap();
    assert!(branches.contains("* main abc"));
}

#[test]
fn status_event_updates_the_sync_cache_before_the_ui_sees_it() {
    let bridge = bridge_with_status();
    let generation = bridge.generation();
    bridge.prefetch(generation).now_or_never().unwrap();
    bridge
        .ingest(&status_event(1, 2), generation)
        .now_or_never()
        .unwrap();
    let status = bridge
        .dispatch(ext_git_state::OP_STATUS, r#"{"repository_id":"root"}"#)
        .unwrap();
    assert!(status.contains("\"revision\":2"));
}

#[test]
fn mutations_and_worktree_paths_are_explicitly_unavailable() {
    let bridge = bridge_with_status();
    let error = bridge
            .dispatch(
                ext_git_state::OP_ACTION,
                r#"{"repository_id":"root","request":{"action":{"action":"stage","path":"note.txt"},"expected_head":null}}"#,
            )
            .unwrap_err();
    assert_eq!(error.kind(), GitErrorKind::Unavailable);
    let error = bridge
        .dispatch(ext_git_state::OP_WORKTREE, r#"{"worktree_id":"task-1"}"#)
        .unwrap_err();
    assert_eq!(error.kind(), GitErrorKind::Unavailable);
}

#[test]
fn subscribers_get_host_events_and_the_initial_resync() {
    let bridge = bridge_with_status();
    let (mut events, resync) = bridge.subscribe();
    let host = QueueEvents::new(vec![status_event(1, 2)]);
    bridge.clone().run(host).now_or_never().unwrap();
    assert!(resync.load(Ordering::Acquire));
    let event = events.try_recv().unwrap();
    assert_eq!(event.event_sequence.value(), 1);
    assert!(events.try_recv().unwrap_err().is_empty());
}

#[test]
fn a_workspace_change_discards_cached_values() {
    let bridge = bridge_with_status();
    let generation = bridge.generation();
    bridge.prefetch(generation).now_or_never().unwrap();
    assert!(bridge.bind_workspace(&WorkspaceId::new("workspace-2")));
    let repositories = bridge
        .dispatch(ext_git_state::OP_REPOSITORIES, "{}")
        .unwrap();
    assert_eq!(repositories, r#"{"repositories":[]}"#);
}
