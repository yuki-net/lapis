//! 接続中の Host 状態と、UI へ公開する購読・共有 view の操作。

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

use crate::{SessionViewReplica, SessionViewWatch, WorkbenchWatch};
use client_core::browser::BrowserConnection;
use futures_channel::mpsc;
use protocol_types::editor_core::WorkspaceId;
use protocol_types::workspace::WorkspaceIdentity;
use protocol_wire::{HostExtensionsListResponse, WorkspaceId as ApiWorkspaceId, WorkspaceSummary};

use super::config::{ConnectionInfo, WorkspaceChoice};
use crate::web_cache::WorkspaceCache;
use crate::web_replica::Replica;
use crate::web_switch::Command;

thread_local! {
    pub(super) static BACKEND: RefCell<Option<BackendState>> = const { RefCell::new(None) };
    /// 同時に複数の切替を開始しない。
    pub(super) static SWITCHING: Cell<bool> = const { Cell::new(false) };
    /// 送信待ちのCommandを流し終えた後、変更系Commandを止める。
    pub(super) static DRAINING: Cell<bool> = const { Cell::new(false) };
    /// Root の再構築が終わるまで保持する切替前の複製。失敗時に元へ戻す。
    pub(super) static PREVIOUS: RefCell<Option<PreviousWorkspace>> = const { RefCell::new(None) };
    /// ページの生存中だけ保持する Workspace ごとの複製。永続化はしない。
    pub(super) static CACHE: RefCell<WorkspaceCache> = const { RefCell::new(WorkspaceCache::new(0)) };
    /// Workspace の view state 共有。UI と同じ watch を共有する。
    pub(super) static SESSION_VIEW: RefCell<SessionViewReplica> =
        RefCell::new(SessionViewReplica::new(SessionViewWatch::new()));
    /// 接続をやり直した回数。接続をまたいで cache を再利用しないための識別子。
    pub(super) static CONNECTION: Cell<u64> = const { Cell::new(0) };
    /// Host から適用が確定した Workbench を UI へ渡す共有スロット。
    pub(super) static WORKBENCH_WATCH: RefCell<Option<WorkbenchWatch>> = const { RefCell::new(None) };
}

pub(super) struct PreviousWorkspace {
    pub(super) workspace: WorkspaceId,
    pub(super) workspace_identity: WorkspaceIdentity,
    pub(super) replica: Replica,
    /// 切替先が保持済みの複製から復元されたか。rollback で切替先を保持へ戻す。
    pub(super) target_was_cached: bool,
}

pub(super) struct BackendState {
    pub(super) connection: Rc<BrowserConnection>,
    pub(super) workspace: WorkspaceId,
    pub(super) workspace_identity: WorkspaceIdentity,
    pub(super) host_name: String,
    pub(super) host_id: Option<String>,
    pub(super) can_switch: bool,
    pub(super) workspaces: Vec<WorkspaceSummary>,
    pub(super) replica: Rc<RefCell<Replica>>,
    pub(super) commands: mpsc::UnboundedSender<Command>,
    pub(super) document_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
    /// 共有 view state の変更通知。tabs の適用は他の通知と独立させる。
    pub(super) session_view_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
    /// Host から確定した Workbench の変更通知。レイアウトの適用は他の通知と独立させる。
    pub(super) workbench_changes: Rc<RefCell<Vec<mpsc::UnboundedSender<()>>>>,
    pub(super) extensions: HostExtensionsListResponse,
    pub(super) extension_session: Option<crate::ExtensionContributionSession>,
    pub(super) extensions_connected: bool,
    pub(super) can_manage_extensions: bool,
}

impl Drop for BackendState {
    fn drop(&mut self) {
        if let Some(session) = &self.extension_session {
            session.disconnect();
        }
        self.connection.disconnect();
    }
}

pub(super) fn api_workspace(id: &WorkspaceId) -> ApiWorkspaceId {
    ApiWorkspaceId::try_from(id).expect("workspace id is valid")
}

/// 現在の接続の識別子。同じページで接続し直した場合に値が変わる。
pub fn connection_generation() -> u64 {
    CONNECTION.with(Cell::get)
}

/// 接続中の Host/Workspace 識別子と切り替え候補を返す。
pub fn connection_info() -> Option<ConnectionInfo> {
    BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend.as_ref()?;
        let workspace_id = state.workspace.as_str().to_owned();
        let connected_name = crate::connected_workspace_name(&state.workspace_identity);
        let workspace_name = if connected_name.trim().is_empty() {
            workspace_id.clone()
        } else {
            connected_name.to_owned()
        };
        Some(ConnectionInfo {
            host_name: state.host_name.clone(),
            host_id: state.host_id.clone(),
            workspace_name,
            workspace_id,
            can_switch: state.can_switch,
            workspaces: state
                .workspaces
                .iter()
                .map(|workspace| WorkspaceChoice {
                    id: workspace.workspace_id.as_str().to_owned(),
                    name: workspace.name.clone(),
                })
                .collect(),
        })
    })
}

pub fn initial_path() -> Option<PathBuf> {
    BACKEND.with(|backend| {
        backend
            .borrow()
            .as_ref()
            .and_then(|state| state.replica.borrow().initial.clone())
    })
}

/// Editor が Host の文書変更通知を購読する。
///
/// Root の再構築でも同じ接続から購読し直せるよう、購読を都度追加する。
pub fn document_changes() -> Option<mpsc::UnboundedReceiver<()>> {
    BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend.as_ref()?;
        let (sender, receiver) = mpsc::unbounded();
        state.document_changes.borrow_mut().push(sender);
        Some(receiver)
    })
}

/// 別 Client が共有したタブ構成の変更を UI が購読する。
pub fn session_view_changes() -> Option<mpsc::UnboundedReceiver<()>> {
    BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend.as_ref()?;
        let (sender, receiver) = mpsc::unbounded();
        state.session_view_changes.borrow_mut().push(sender);
        Some(receiver)
    })
}

/// 共有 view state の watch。UI はこれを通じて適用対象を読む。
pub fn session_view_watch() -> SessionViewWatch {
    SESSION_VIEW.with(|session| session.borrow().watch().clone())
}

/// Host から適用が確定した Workbench の変更を UI が購読する。
pub fn workbench_changes() -> Option<mpsc::UnboundedReceiver<()>> {
    BACKEND.with(|backend| {
        let backend = backend.borrow();
        let state = backend.as_ref()?;
        let (sender, receiver) = mpsc::unbounded();
        state.workbench_changes.borrow_mut().push(sender);
        Some(receiver)
    })
}

/// Host から受けた Workbench を UI と共有する watch を設定する。
pub fn bind_workbench_watch(watch: WorkbenchWatch) {
    WORKBENCH_WATCH.with(|current| *current.borrow_mut() = Some(watch));
}

/// event pump が確定値を公開する先の watch。未設定なら `None`。
pub(super) fn bound_workbench_watch() -> Option<WorkbenchWatch> {
    WORKBENCH_WATCH.with(|watch| watch.borrow().clone())
}

/// 共有中の workspace に対する snapshot を取り込み直す（再接続・復帰時）。
pub fn resync_session_view() {
    BACKEND.with(|backend| {
        if let Some(state) = backend.borrow().as_ref()
            && let Err(error) = state.commands.unbounded_send(Command::ResyncView)
        {
            web_sys::console::warn_1(&format!("Workspace view を再同期できません: {error}").into());
        }
    });
}

/// 自分のタブ構成を共有へ送る。null 相当の view は送らない。
/// キューへ渡せたときだけ `true` を返し、呼び出し側は成功時だけ署名を確定する。
pub fn publish_session_view(view: protocol_types::workbench::WorkspaceView) -> bool {
    SESSION_VIEW.with(|session| session.borrow().begin_local(&view));
    if send_view(view) {
        return true;
    }
    // 送れなかった値は記録からも外し、後続の event を誤って捨てない。
    SESSION_VIEW.with(|session| session.borrow().abort_local());
    false
}

/// キューへ渡せたときだけ `true`。
fn send_view(view: protocol_types::workbench::WorkspaceView) -> bool {
    BACKEND.with(|backend| match backend.borrow().as_ref() {
        Some(state) => state
            .commands
            .unbounded_send(Command::PublishView { view })
            .is_ok(),
        None => false,
    })
}

/// 送信する view を先に記録し、自分の更新が event で戻っても再適用しない。
/// `publish_session_view` が記録するため、通常は UI から直接呼ばない。
pub fn begin_local_session_view(view: &protocol_types::workbench::WorkspaceView) {
    SESSION_VIEW.with(|session| session.borrow().begin_local(view));
}

pub fn close_session_view() {
    BACKEND.with(|backend| {
        if let Some(state) = backend.borrow().as_ref() {
            let _ = state.commands.unbounded_send(Command::CloseView);
        }
    });
}
