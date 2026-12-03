//! Workspace の event 購読と、届いた Terminal の状態変化の蓄積。

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use host_local_terminal::TerminalService;
use protocol_wire::{
    EventBody, RequestBody, ResponseBody, TerminalEvent, TerminalId, TerminalRequest,
    TerminalResponse, TerminalSnapshot, WorkspaceId,
};

use super::{HostTerminals, Located, RESUBSCRIBE_DELAY};
use crate::features::Connections;

/// Connection ごとに共有する、Terminal の識別と push された変化。
///
/// 購読スレッドが書き、UI 側の `drain` が読む。
pub(super) struct Pushed {
    pub(super) sessions: Mutex<BTreeMap<String, Located>>,
    pub(super) outputs: Mutex<BTreeMap<String, Vec<TerminalEvent>>>,
    pub(super) notify: futures_channel::mpsc::UnboundedSender<()>,
}

impl Pushed {
    pub(super) fn push(&self, id: &TerminalId, event: TerminalEvent) {
        let Ok(mut outputs) = self.outputs.lock() else {
            return;
        };
        outputs
            .entry(id.as_str().to_owned())
            .or_default()
            .push(event);
        drop(outputs);
        let _ = self.notify.unbounded_send(());
    }

    pub(super) fn forget(&self, id: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.remove(id);
        }
        if let Ok(mut outputs) = self.outputs.lock() {
            outputs.remove(id);
        }
    }
}

impl HostTerminals {
    /// Workspace の event 購読を始める。購読は Workspace ごとに 1 本だけ作る。
    pub(super) fn subscribe(&self, workspace: WorkspaceId) {
        let name = workspace.as_str().to_owned();
        let Ok(mut subscribed) = self.subscribed.lock() else {
            return;
        };
        if !subscribed.insert(name.clone()) {
            return;
        }
        drop(subscribed);
        let client = self.host.clone();
        let embedded = self.embedded.clone();
        let pushed = Arc::clone(&self.pushed);
        let lifetime = Arc::downgrade(&self._lifetime);
        let spawned = std::thread::Builder::new()
            .name("snowfairy-terminal-events".to_owned())
            .spawn(move || {
                let connections = Connections::new(client.clone());
                while lifetime.upgrade().is_some() {
                    if let Ok(receiver) = client.subscribe_workspace(workspace.clone()) {
                        resync(&connections, embedded.as_ref(), &pushed, &workspace);
                        receive(&pushed, receiver);
                    }
                    std::thread::sleep(RESUBSCRIBE_DELAY);
                }
            });
        if spawned.is_err()
            && let Ok(mut subscribed) = self.subscribed.lock()
        {
            subscribed.remove(&name);
        }
    }
}

pub(super) fn unexpected() -> protocol_types::terminal::TerminalError {
    protocol_types::terminal::TerminalError::new("Unexpected terminal response")
}

/// Host が送る Workspace 相対 path を Client の path へ戻す。
fn client_path(root: &Path, relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(relative)
    }
}

pub(super) fn rebase_snapshot(mut snapshot: TerminalSnapshot, root: &Path) -> TerminalSnapshot {
    snapshot.cwd = client_path(root, &snapshot.cwd);
    snapshot
}

fn rebase_event(event: TerminalEvent, root: &Path) -> TerminalEvent {
    match event {
        TerminalEvent::Snapshot(snapshot) => {
            TerminalEvent::Snapshot(rebase_snapshot(snapshot, root))
        }
        other => other,
    }
}

/// 購読中に届いた状態変化を Terminal ごとに溜める。購読が切れたら戻る。
fn receive(pushed: &Pushed, receiver: host_runtime::BackendEventReceiver) {
    while let Ok(event) = receiver.recv() {
        let EventBody::TerminalOutput {
            terminal_id, event, ..
        } = event.body
        else {
            continue;
        };
        let root = pushed.sessions.lock().ok().and_then(|sessions| {
            sessions
                .get(terminal_id.as_str())
                .map(|located| located.root.clone())
        });
        let event = match root {
            Some(root) => rebase_event(event, &root),
            None => event,
        };
        pushed.push(&terminal_id, event);
    }
}

/// 購読し直した Workspace の Terminal を `attach` で復帰させる。
///
/// 切断中の出力は取り戻せないため、現在の画面を起点にし、以降の差分だけを重ねる。
fn resync(
    connections: &Connections,
    embedded: Option<&Arc<TerminalService>>,
    pushed: &Pushed,
    workspace: &WorkspaceId,
) {
    let targets = pushed
        .sessions
        .lock()
        .map(|sessions| {
            sessions
                .iter()
                .filter(|(_, located)| &located.workspace == workspace)
                .map(|(id, located)| (TerminalId::new(id.clone()), located.root.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for (id, root) in targets {
        let snapshot = match embedded {
            Some(service) => service.attach(workspace.as_str(), &id),
            None => {
                let request = TerminalRequest::Attach {
                    workspace_id: workspace.clone(),
                    cwd: None,
                    id: id.clone(),
                };
                connections
                    .connect(workspace.clone())
                    .and_then(|client| {
                        client
                            .request(RequestBody::Terminal(request))
                            .map_err(|error| error.to_string())
                    })
                    .map_err(protocol_types::terminal::TerminalError::new)
                    .and_then(|response| match response {
                        ResponseBody::Terminal(TerminalResponse::Attached { snapshot }) => {
                            Ok(rebase_snapshot(snapshot, &root))
                        }
                        ResponseBody::Error(error) => {
                            Err(protocol_types::terminal::TerminalError::new(
                                error
                                    .detail
                                    .unwrap_or_else(|| error.code.as_str().to_owned()),
                            ))
                        }
                        _ => Err(unexpected()),
                    })
            }
        };
        if let Ok(snapshot) = snapshot {
            pushed.push(&id, TerminalEvent::Snapshot(snapshot));
        }
    }
}
