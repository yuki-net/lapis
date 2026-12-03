use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use client_state::{ConversationRecord, ConversationViewState, WorkbenchWatch, WorkspaceViewState};
use protocol_types::editor_core::{ConversationId, DocumentId, WorkspaceId};
use protocol_types::workbench::{VersionedViewState, ZoneLayoutViewState};

use crate::{HostConversationRepository, LocalConversationRepository};

pub(super) struct SharedWorkbench {
    pub(super) state: Mutex<VersionedViewState>,
    pub(super) subscribers: Mutex<Vec<std::sync::mpsc::Sender<u64>>>,
    pub(super) subscription_observer: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}

impl Default for SharedWorkbench {
    fn default() -> Self {
        Self {
            state: Mutex::new(VersionedViewState::default()),
            subscribers: Mutex::new(Vec::new()),
            subscription_observer: Mutex::new(None),
        }
    }
}

impl protocol_types::workbench::WorkbenchConnection for SharedWorkbench {
    fn get(&self, _: &WorkspaceId) -> Result<VersionedViewState, String> {
        Ok(self.state.lock().unwrap().clone())
    }

    fn update(
        &self,
        _: &WorkspaceId,
        expected: u64,
        view: ConversationViewState,
    ) -> Result<protocol_types::workbench::WorkbenchUpdate, String> {
        let result = {
            let mut state = self.state.lock().unwrap();
            match state.update(expected, view) {
                Ok(_) => Ok(protocol_types::workbench::WorkbenchUpdate::Updated(
                    state.clone(),
                )),
                Err(protocol_types::workbench::ViewUpdateError::Conflict { .. }) => Ok(
                    protocol_types::workbench::WorkbenchUpdate::Conflict(state.clone()),
                ),
                Err(_) => Err("overflow".into()),
            }
        };
        if let Ok(protocol_types::workbench::WorkbenchUpdate::Updated(state)) = &result {
            self.subscribers
                .lock()
                .unwrap()
                .retain(|subscriber| subscriber.send(state.revision).is_ok());
        }
        result
    }

    fn subscribe(
        &self,
        _: &WorkspaceId,
    ) -> Result<Box<dyn protocol_types::workbench::WorkbenchSubscription>, String> {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.subscribers.lock().unwrap().push(sender);
        if let Some(observer) = self.subscription_observer.lock().unwrap().take() {
            let _ = observer.send(());
        }
        Ok(Box::new(SharedSubscription(receiver)))
    }
}

struct SharedSubscription(std::sync::mpsc::Receiver<u64>);

impl protocol_types::workbench::WorkbenchSubscription for SharedSubscription {
    fn recv_timeout(&mut self, timeout: std::time::Duration) -> Result<Option<u64>, String> {
        match self.0.recv_timeout(timeout) {
            Ok(revision) => Ok(Some(revision)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("subscription closed".into())
            }
        }
    }
}

pub(super) fn tabs_view(tabs: &[&str]) -> ConversationViewState {
    use protocol_types::workbench::{
        TabRef, ZoneLayoutViewState, ZonePanelViewState, ZoneViewState,
    };
    let tabs = tabs
        .iter()
        .map(|id| TabRef::Document {
            id: DocumentId::new(*id),
        })
        .collect::<Vec<_>>();
    ConversationViewState {
        layout: Some(ZoneLayoutViewState {
            version: protocol_types::workbench::ZONE_LAYOUT_VERSION,
            zones: vec![ZoneViewState {
                position: "main".to_owned(),
                open: true,
                extent_ratio: 1.0,
                layout: None,
                panels: vec![ZonePanelViewState {
                    id: "panel".to_owned(),
                    active_tab: tabs.first().cloned(),
                    tabs,
                    pinned_tabs: Vec::new(),
                    open: true,
                }],
            }],
            bottom_span_left: false,
            bottom_span_right: false,
        }),
        ..Default::default()
    }
}

pub(super) fn tab_ids(view: &ConversationViewState) -> Vec<&str> {
    use protocol_types::workbench::TabRef;
    view.layout
        .as_ref()
        .and_then(|layout| layout.zones.first())
        .and_then(|zone| zone.panels.first())
        .map(|panel| {
            panel
                .tabs
                .iter()
                .map(|tab| match tab {
                    TabRef::Document { id } => id.as_str(),
                    _ => "",
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn wait_for_workbench(
    watch: &WorkbenchWatch,
    previous: u64,
) -> (u64, ConversationViewState) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < deadline {
        if let Some(found) = watch.take_if_changed(previous) {
            return found;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("Workbenchの変更が公開されませんでした");
}

pub(super) fn conversation_record(root: &Path) -> ConversationRecord {
    ConversationRecord {
        id: ConversationId::new("conversation-1"),
        title: "Web".to_owned(),
        workspace: WorkspaceViewState {
            root: Some(root.to_owned()),
            open_documents: Vec::new(),
            active_path: None,
            active_document_id: None,
        },
        view: ConversationViewState::default(),
        terminals: Vec::new(),
        sub_root: None,
        active_worktree: None,
        source_role: client_state::SourceRole::Primary,
        other_workspace: None,
        other_terminals: Vec::new(),
        parked_sources: Vec::new(),
    }
}

pub(super) fn view_with_active_tabs() -> ConversationViewState {
    tabs_view(&["doc-a", "doc-b"])
}

pub(super) fn active_tab_id(view: &ZoneLayoutViewState) -> Option<&str> {
    use protocol_types::workbench::TabRef;
    match view.zones[0].panels[0].active_tab.as_ref() {
        Some(TabRef::Document { id }) => Some(id.as_str()),
        _ => None,
    }
}

pub(super) fn assert_shared_view_has_no_active_tabs(view: &ConversationViewState) {
    let layout = view.layout.as_ref().unwrap();
    assert_eq!(active_tab_id(layout), None);
    assert_eq!(tab_ids(view), ["doc-a", "doc-b"]);
}

/// Workspace ごとの呼び出しを記録する fake 接続。Workspace を持たない間の
/// no-op と、切替・閉鎖後の購読 thread の停止を確認する。
pub(super) struct TrackedWorkbench {
    state: Mutex<TrackedState>,
    subscribe_signal: std::sync::mpsc::Sender<WorkspaceId>,
    subscribe_receiver: Mutex<std::sync::mpsc::Receiver<WorkspaceId>>,
}

#[derive(Default)]
pub(super) struct TrackedState {
    views: std::collections::HashMap<WorkspaceId, VersionedViewState>,
    pub(super) calls: Vec<TrackedCall>,
    subscribers: std::collections::HashMap<WorkspaceId, Vec<std::sync::mpsc::Sender<u64>>>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum TrackedCall {
    Get(WorkspaceId),
    Update(WorkspaceId),
    Subscribe(WorkspaceId),
}

impl TrackedWorkbench {
    pub(super) fn new() -> Self {
        let (signal, receiver) = std::sync::mpsc::channel();
        Self {
            state: Mutex::new(TrackedState::default()),
            subscribe_signal: signal,
            subscribe_receiver: Mutex::new(receiver),
        }
    }

    pub(super) fn calls(&self) -> Vec<TrackedCall> {
        self.state.lock().unwrap().calls.clone()
    }

    pub(super) fn count(&self, predicate: impl Fn(&TrackedCall) -> bool) -> usize {
        self.state
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|call| predicate(call))
            .count()
    }

    /// 条件が満たされるまで待つ。購読 thread の初回取り込み完了の確認に使う。
    pub(super) fn wait_for(&self, predicate: impl Fn(&TrackedState) -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            if predicate(&self.state.lock().unwrap()) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// 指定した Workspace の購読が始まるまで待つ。
    pub(super) fn wait_subscribe(&self, workspace: &WorkspaceId) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return false;
            }
            match self
                .subscribe_receiver
                .lock()
                .unwrap()
                .recv_timeout(remaining)
            {
                Ok(found) if &found == workspace => return true,
                Ok(_) => continue,
                Err(_) => return false,
            }
        }
    }

    /// 別 Client として Workspace を直接更新し、購読者へ通知する。
    pub(super) fn update_remote(&self, workspace: &WorkspaceId, view: ConversationViewState) {
        let revision = {
            let mut state = self.state.lock().unwrap();
            let entry = state.views.entry(workspace.clone()).or_default();
            let expected = entry.revision;
            entry.update(expected, view).unwrap();
            entry.revision
        };
        if let Some(subscribers) = self.state.lock().unwrap().subscribers.get_mut(workspace) {
            subscribers.retain(|sender| sender.send(revision).is_ok());
        }
    }
}

impl protocol_types::workbench::WorkbenchConnection for TrackedWorkbench {
    fn get(&self, workspace: &WorkspaceId) -> Result<VersionedViewState, String> {
        let mut state = self.state.lock().unwrap();
        state.calls.push(TrackedCall::Get(workspace.clone()));
        Ok(state.views.get(workspace).cloned().unwrap_or_default())
    }

    fn update(
        &self,
        workspace: &WorkspaceId,
        expected: u64,
        view: ConversationViewState,
    ) -> Result<protocol_types::workbench::WorkbenchUpdate, String> {
        let mut state = self.state.lock().unwrap();
        state.calls.push(TrackedCall::Update(workspace.clone()));
        let (snapshot, updated) = {
            let entry = state.views.entry(workspace.clone()).or_default();
            match entry.update(expected, view) {
                Ok(_) => (entry.clone(), true),
                Err(protocol_types::workbench::ViewUpdateError::Conflict { .. }) => {
                    (entry.clone(), false)
                }
                Err(_) => return Err("overflow".into()),
            }
        };
        if updated && let Some(subscribers) = state.subscribers.get_mut(workspace) {
            subscribers.retain(|sender| sender.send(snapshot.revision).is_ok());
        }
        Ok(if updated {
            protocol_types::workbench::WorkbenchUpdate::Updated(snapshot)
        } else {
            protocol_types::workbench::WorkbenchUpdate::Conflict(snapshot)
        })
    }

    fn subscribe(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Box<dyn protocol_types::workbench::WorkbenchSubscription>, String> {
        let (sender, receiver) = std::sync::mpsc::channel();
        {
            let mut state = self.state.lock().unwrap();
            state.calls.push(TrackedCall::Subscribe(workspace.clone()));
            state
                .subscribers
                .entry(workspace.clone())
                .or_default()
                .push(sender);
        }
        let _ = self.subscribe_signal.send(workspace.clone());
        Ok(Box::new(SharedSubscription(receiver)))
    }
}

pub(super) fn tracked_repository(
    directory: &Path,
    workbench: &Arc<TrackedWorkbench>,
    watch: &WorkbenchWatch,
) -> (HostConversationRepository, Arc<LocalConversationRepository>) {
    let local = Arc::new(LocalConversationRepository::new(
        directory.join("conversations.json"),
    ));
    let repository =
        HostConversationRepository::new(local.clone(), workbench.clone(), watch.clone());
    (repository, local)
}
