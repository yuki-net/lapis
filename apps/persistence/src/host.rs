use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use ::protocol_types::workspace::WorkspaceError;
use client_state::{
    ConversationRecord, ConversationRepository, ConversationState, ConversationViewState, Project,
    WorkbenchSync, WorkbenchSyncResult, WorkbenchWatch, WorkspaceViewState,
};
use protocol_types::editor_core::{ConversationId, WorkspaceId};
use protocol_types::workbench::WorkbenchConnection;

/// ローカル保存に加えて、現在開いている Workspace の Workbench を Host へ公開する。
/// Workspace を持たない間は共有せず、後から開いた Workspace でも同期を開始する。
pub struct HostConversationRepository {
    local: Arc<dyn ConversationRepository>,
    connection: Arc<dyn WorkbenchConnection>,
    watch: WorkbenchWatch,
    active: Mutex<Option<ActiveSync>>,
}

/// 現在の Workspace に対する Workbench 同期と、その購読 thread の停止指示。
struct ActiveSync {
    workspace: WorkspaceId,
    sync: Arc<Mutex<WorkbenchSync>>,
    stop: Arc<AtomicBool>,
}

impl HostConversationRepository {
    pub fn new(
        local: Arc<dyn ConversationRepository>,
        connection: Arc<dyn WorkbenchConnection>,
        watch: WorkbenchWatch,
    ) -> Self {
        Self {
            local,
            connection,
            watch,
            active: Mutex::new(None),
        }
    }

    /// 現在の同期を取り出す。共有中の Workspace が無ければ None。
    fn current_sync(&self) -> Option<Arc<Mutex<WorkbenchSync>>> {
        self.active
            .lock()
            .ok()?
            .as_ref()
            .map(|active| active.sync.clone())
    }

    /// Workspace の購読 thread を起動する。stop が立つと thread は次の受信で終了し、
    /// それ以降は watch へ公開しない。
    fn spawn_subscription(
        &self,
        workspace: &WorkspaceId,
        sync: Arc<Mutex<WorkbenchSync>>,
        stop: Arc<AtomicBool>,
    ) {
        let connection = self.connection.clone();
        let watch = self.watch.clone();
        let workspace = workspace.clone();
        std::thread::spawn(move || {
            let mut subscription = match connection.subscribe(&workspace) {
                Ok(subscription) => subscription,
                Err(error) => {
                    if !stop.load(Ordering::Acquire) {
                        eprintln!("Workbench購読を開始できません: {error}");
                    }
                    return;
                }
            };
            // 購読開始前に取りこぼした変更を一度だけ取り込み、以降は通知だけで動く。
            if stop.load(Ordering::Acquire) {
                return;
            }
            if !refresh_and_publish(&sync, &watch) {
                return;
            }
            loop {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                match subscription.recv_timeout(std::time::Duration::from_secs(30)) {
                    Ok(Some(_)) => {}
                    Ok(None) => continue,
                    Err(error) => {
                        if !stop.load(Ordering::Acquire) {
                            eprintln!("Workbench購読が終了しました: {error}");
                        }
                        return;
                    }
                }
                // 停止後に届いた通知ではもう公開しない。
                if stop.load(Ordering::Acquire) {
                    return;
                }
                if !refresh_and_publish(&sync, &watch) {
                    return;
                }
            }
        });
    }

    fn shared_view(
        &self,
        view: &ConversationViewState,
        workspace: &WorkspaceViewState,
    ) -> Option<ConversationViewState> {
        let active = self.active.lock().ok()?;
        let current = active.as_ref()?;
        let shared = workspace.to_shared(current.workspace.clone()).ok()?;
        // Hostの共有状態にはClient固有のアクティブタブを残さない。
        // ローカル保存は元のviewを使うため、自Clientの復元用には残る。
        Some(ConversationViewState {
            workspace: Some(shared),
            ..view.clone().for_shared_workbench()
        })
    }

    /// 同じ内容の再送でrevisionを進めず、Hostの購読者を不要に起床させない。
    fn publish(&self, view: ConversationViewState) -> Result<(), WorkspaceError> {
        let Some(sync) = self.current_sync() else {
            // 共有中の Workspace が無い間はローカル保存だけ行う。
            return Ok(());
        };
        let mut sync = sync
            .lock()
            .map_err(|_| WorkspaceError::new("Workbench同期のlockに失敗しました"))?;
        if sync.confirmed().and_then(|state| state.view.as_ref()) == Some(&view) {
            return Ok(());
        }
        match sync.save(view) {
            Ok(WorkbenchSyncResult::Updated(_)) | Ok(WorkbenchSyncResult::Conflict(_)) => Ok(()),
            Err(error) => Err(WorkspaceError::new(error)),
        }
    }
}

/// Hostの正本を取り直し、変化があればUIへ公開する。lock異常だけを中断条件にする。
fn refresh_and_publish(sync: &Mutex<WorkbenchSync>, watch: &WorkbenchWatch) -> bool {
    let Ok(mut sync) = sync.lock() else {
        eprintln!("Workbench同期のlockに失敗しました");
        return false;
    };
    match sync.refresh() {
        Ok(Some(state)) => {
            if let Some(view) = state.view.clone() {
                watch.publish(state.revision, view);
            }
        }
        Ok(None) => {}
        Err(error) => eprintln!("Workbenchを再取得できません: {error}"),
    }
    true
}

impl ConversationRepository for HostConversationRepository {
    fn load(&self) -> Result<ConversationState, WorkspaceError> {
        self.local.load()
    }

    fn save(
        &self,
        expected: &ConversationState,
        projects: &[Project],
        records: &[ConversationRecord],
        active: &ConversationId,
    ) -> Result<(), WorkspaceError> {
        let record = records
            .iter()
            .find(|record| &record.id == active)
            .or_else(|| records.first());
        if let Some(record) = record
            && let Some(view) = self.shared_view(&record.view, &record.workspace)
        {
            // 反映を保存より先に行い、ディスク保存の完了を他Clientへ待たせない。
            if let Err(error) = self.publish(view) {
                eprintln!("WorkbenchをHostへ通知できません: {error}");
            }
        }
        self.local.save(expected, projects, records, active)?;
        Ok(())
    }

    fn publish_workbench(
        &self,
        view: &ConversationViewState,
        workspace: &WorkspaceViewState,
    ) -> Result<(), WorkspaceError> {
        match self.shared_view(view, workspace) {
            Some(view) => self.publish(view),
            None => Ok(()),
        }
    }

    fn accept_workbench_remote(&self) -> Result<Option<ConversationViewState>, WorkspaceError> {
        let Some(sync) = self.current_sync() else {
            return Ok(None);
        };
        let mut sync = sync
            .lock()
            .map_err(|_| WorkspaceError::new("Workbench同期のlockに失敗しました"))?;
        let state = sync.accept_remote().map_err(WorkspaceError::new)?;
        Ok(state.view.map(|mut view| {
            view.workspace = None;
            view
        }))
    }

    fn retry_workbench_local(&self) -> Result<(), WorkspaceError> {
        let Some(sync) = self.current_sync() else {
            return Ok(());
        };
        let mut sync = sync
            .lock()
            .map_err(|_| WorkspaceError::new("Workbench同期のlockに失敗しました"))?;
        sync.retry_local().map_err(WorkspaceError::new)?;
        Ok(())
    }

    fn set_workspace(&self, workspace: Option<&WorkspaceId>) {
        let Ok(mut active) = self.active.lock() else {
            eprintln!("Workbench同期のlockに失敗しました");
            return;
        };
        let current = active.as_ref().map(|current| current.workspace.clone());
        // 同じ Workspace の再設定では同期も購読 thread も再開しない。
        if current.as_ref() == workspace {
            return;
        }
        if let Some(old) = active.take() {
            // 購読 thread は次の受信(通知またはtimeout)で停止を検知して終了する。
            old.stop.store(true, Ordering::Release);
        }
        let Some(workspace) = workspace.cloned() else {
            return;
        };
        let mut sync = WorkbenchSync::new(self.connection.clone());
        match sync.open(workspace.clone()) {
            Ok(state) => {
                if let Some(view) = state.view.clone() {
                    self.watch.publish(state.revision, view);
                }
            }
            Err(error) => {
                eprintln!("HostのWorkbenchを開けません: {error}");
                return;
            }
        }
        let sync = Arc::new(Mutex::new(sync));
        let stop = Arc::new(AtomicBool::new(false));
        self.spawn_subscription(&workspace, sync.clone(), stop.clone());
        *active = Some(ActiveSync {
            workspace,
            sync,
            stop,
        });
    }
}
