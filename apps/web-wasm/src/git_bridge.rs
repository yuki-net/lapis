//! Web の同期 Git port を、Git 拡張の dispatch と `extension.event` で満たす cache。
//!
//! Web の UI は Desktop と同じ同期 `GitConnection` を呼ぶ。ブラウザーには同期で
//! WebTransport を待つ手段が無いため、読み取り結果はここで先に取り込み、
//! dispatch は cache から返す。変更操作は同期 port に結果を載せられないので
//! `GitErrorKind::Unavailable` を返す（黙って成功にしない）。
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    future::Future,
    pin::Pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use futures_channel::mpsc;
use ext_git_contract::{
    GitError, GitErrorKind, GitRepositorySnapshot, GitRepositoryStatus, GitSnapshot,
    WorktreeSnapshot, WorktreeState,
};
use serde_json::{Value, json};
use protocol_types::editor_core::{TaskId, WorkspaceId};
use protocol_wire::{EventBody, EventEnvelope};

pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Git 拡張の dispatch を送る port。実装は認証済みの Host 接続を持つ。
pub(crate) trait WebGitWire {
    fn dispatch<'a>(
        &'a self,
        operation: &'a str,
        payload: String,
    ) -> BoxFuture<'a, Result<String, String>>;
}

/// Host の event stream。テストでは queue で置き換える。
pub(crate) trait WebGitEvents {
    fn next_event<'a>(&'a mut self) -> BoxFuture<'a, Option<EventEnvelope>>;
}

/// 1 回の先読みで取得する diff の上限。超過分は操作時に明示的な error になる。
const MAX_PREFETCH_DIFFS: usize = 128;
/// 1 つの patch を cache に載せる上限。大きな差分でブラウザーのメモリーを圧迫しない。
const MAX_DIFF_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Target {
    repository: Option<String>,
    worktree: Option<TaskId>,
}

impl Target {
    fn from_payload(payload: &Value) -> Self {
        if let Some(worktree) = payload.get("worktree_id").and_then(Value::as_str) {
            return Self {
                repository: None,
                worktree: Some(TaskId::new(worktree)),
            };
        }
        let repository = payload
            .get("repository_id")
            .and_then(Value::as_str)
            .unwrap_or("root");
        Self {
            repository: Some(repository.to_owned()),
            worktree: None,
        }
    }

    fn action_payload(&self) -> Value {
        match &self.worktree {
            Some(worktree) => json!({ "worktree_id": worktree.as_str() }),
            None => json!({
                "repository_id": self.repository.as_deref().unwrap_or("root"),
            }),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct StatusKey(Target);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DiffKey {
    target: Target,
    path: String,
    staged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ActionKind {
    Branches,
    History,
    Stashes,
}

impl ActionKind {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "branches" => Some(Self::Branches),
            "history" => Some(Self::History),
            "stashes" => Some(Self::Stashes),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Branches => "branches",
            Self::History => "history",
            Self::Stashes => "stashes",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ActionKey {
    target: Target,
    kind: ActionKind,
}

type Entry = Result<Value, String>;

#[derive(Default)]
struct Cache {
    workspace: Option<WorkspaceId>,
    repositories: Option<Entry>,
    statuses: HashMap<StatusKey, Entry>,
    diffs: HashMap<DiffKey, Entry>,
    actions: HashMap<ActionKey, Entry>,
    worktrees: Option<Entry>,
}

impl Cache {
    fn reset(&mut self, workspace: WorkspaceId) {
        *self = Self {
            workspace: Some(workspace),
            ..Self::default()
        };
    }
}

struct Subscriber {
    events: mpsc::UnboundedSender<EventEnvelope>,
    resync: Arc<AtomicBool>,
}

/// Git 拡張の読み取り cache と event の分配。
pub(crate) struct WebGitBridge {
    wire: Rc<dyn WebGitWire>,
    cache: RefCell<Cache>,
    subscribers: RefCell<Vec<Subscriber>>,
    connection: Cell<u64>,
    generation: Cell<u64>,
    pump_started: Cell<bool>,
}

impl WebGitBridge {
    pub(crate) fn new(wire: Rc<dyn WebGitWire>) -> Rc<Self> {
        Rc::new(Self {
            wire,
            cache: RefCell::new(Cache::default()),
            subscribers: RefCell::new(Vec::new()),
            connection: Cell::new(0),
            generation: Cell::new(0),
            pump_started: Cell::new(false),
        })
    }

    /// 接続し直した場合に cache と購読を捨てる。
    pub(crate) fn bind_connection(&self, connection: u64) {
        if self.connection.replace(connection) == connection {
            return;
        }
        let workspace = self.cache.borrow().workspace.clone();
        if let Some(workspace) = workspace {
            self.cache.borrow_mut().reset(workspace);
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        self.pump_started.set(false);
    }

    /// 表示対象の Workspace を確定する。変わった場合だけ cache を捨てる。
    pub(crate) fn bind_workspace(&self, workspace: &WorkspaceId) -> bool {
        let changed = self.cache.borrow().workspace.as_ref() != Some(workspace);
        if changed {
            self.cache.borrow_mut().reset(workspace.clone());
            self.generation.set(self.generation.get().wrapping_add(1));
            self.pump_started.set(false);
        }
        changed
    }

    /// 現在の Workspace の先読みを開始する。既に開始済みなら `false`。
    pub(crate) fn start_pump(&self) -> bool {
        if self.pump_started.replace(true) {
            return false;
        }
        true
    }

    pub(crate) fn stop_pump(&self) {
        self.pump_started.set(false);
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub(crate) fn subscribe(&self) -> (mpsc::UnboundedReceiver<EventEnvelope>, Arc<AtomicBool>) {
        let (sender, receiver) = mpsc::unbounded();
        let resync = Arc::new(AtomicBool::new(false));
        self.subscribers.borrow_mut().push(Subscriber {
            events: sender,
            resync: resync.clone(),
        });
        (receiver, resync)
    }

    fn notify_resync(&self) {
        self.subscribers
            .borrow()
            .iter()
            .for_each(|subscriber| subscriber.resync.store(true, Ordering::Release));
    }

    fn forward(&self, event: &EventEnvelope) {
        self.subscribers
            .borrow_mut()
            .retain(|subscriber| subscriber.events.unbounded_send(event.clone()).is_ok());
    }

    /// 同期 port へ返す。cache に無い読み取りは「読み込み中」として明示する。
    pub(crate) fn dispatch(&self, operation: &str, payload: &str) -> Result<String, GitError> {
        let payload: Value = serde_json::from_str(payload)
            .map_err(|_| GitError::new(GitErrorKind::Io, "Git 要求が不正です"))?;
        let value = match operation {
            ext_git_state::OP_REPOSITORIES => self
                .cache
                .borrow()
                .repositories
                .clone()
                .unwrap_or_else(|| Ok(json!({ "repositories": [] }))),
            ext_git_state::OP_STATUS => {
                let key = StatusKey(Target::from_payload(&payload));
                self.cache
                    .borrow()
                    .statuses
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| {
                        Err("Git status を読み込み中です。少し待って開き直してください".to_owned())
                    })
            }
            ext_git_state::OP_DIFF => {
                let path = path_of(&payload)?;
                let key = DiffKey {
                    target: Target::from_payload(&payload),
                    path,
                    staged: false,
                };
                match self.cache.borrow().diffs.get(&key).cloned() {
                    Some(entry) => entry,
                    None => Err("差分を読み込み中です。少し待って選び直してください".to_owned()),
                }
            }
            ext_git_state::OP_ACTION => return self.action(&payload),
            ext_git_state::OP_WORKTREES => self
                .cache
                .borrow()
                .worktrees
                .clone()
                .unwrap_or_else(|| Ok(json!({ "worktrees": [] }))),
            ext_git_state::OP_WORKTREE
            | ext_git_state::OP_CREATE_WORKTREE
            | ext_git_state::OP_IMPORT_FILE
            | ext_git_state::OP_DISCARD_WORKTREE => {
                return Err(GitError::new(
                    GitErrorKind::Unavailable,
                    "Web では Worktree の作業環境を切り替えられません",
                ));
            }
            _ => {
                return Err(GitError::new(GitErrorKind::Io, "Git 拡張の操作が不正です"));
            }
        };
        value
            .map(|value| value.to_string())
            .map_err(|message| GitError::new(GitErrorKind::Io, message))
    }

    fn action(&self, payload: &Value) -> Result<String, GitError> {
        let action = payload
            .get("request")
            .and_then(|request| request.get("action"))
            .ok_or_else(|| GitError::new(GitErrorKind::Io, "Git 操作が不正です"))?;
        let name = action
            .get("action")
            .and_then(Value::as_str)
            .ok_or_else(|| GitError::new(GitErrorKind::Io, "Git 操作が不正です"))?;
        let target = Target::from_payload(payload);
        if let Some(kind) = ActionKind::from_name(name) {
            let key = ActionKey { target, kind };
            let entry = self.cache.borrow().actions.get(&key).cloned();
            return match entry {
                Some(Ok(value)) => Ok(value.to_string()),
                Some(Err(message)) => Err(GitError::new(GitErrorKind::Io, message)),
                None => Err(loading_action()),
            };
        }
        if name == "diff" {
            let path = action
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| GitError::new(GitErrorKind::Io, "Diff path が不正です"))?;
            let key = DiffKey {
                target,
                path: path.to_owned(),
                staged: action
                    .get("staged")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            let entry = self.cache.borrow().diffs.get(&key).cloned();
            return match entry {
                Some(Ok(diff)) => Ok(json!({
                    "result": {
                        "output": "",
                        "diff": diff,
                        "stashes": [],
                    }
                })
                .to_string()),
                Some(Err(message)) => Err(GitError::new(GitErrorKind::Io, message)),
                None => Err(loading_diff()),
            };
        }
        Err(GitError::new(
            GitErrorKind::Unavailable,
            "Web では Git の変更操作はまだ接続していません",
        ))
    }
}

fn path_of(payload: &Value) -> Result<String, GitError> {
    payload
        .get("path")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| GitError::new(GitErrorKind::Io, "Diff path が不正です"))
}

fn snapshot_of(response: &Value) -> Option<Value> {
    response.get("snapshot").cloned()
}

fn loading_diff() -> GitError {
    GitError::new(
        GitErrorKind::Io,
        "差分を読み込み中です。少し待って選び直してください",
    )
}

fn loading_action() -> GitError {
    GitError::new(
        GitErrorKind::Io,
        "Git の情報を読み込み中です。少し待って開き直してください",
    )
}

mod prefetch;
mod stream;
#[cfg(test)]
mod tests;

#[cfg(target_arch = "wasm32")]
pub(crate) use stream::WebGitStream;
