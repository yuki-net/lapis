use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use crate::domain::{DocumentRegistry, DocumentResource, workbench_state};
use ::protocol_types::document::Document;
use protocol_types::text::TextEdit;
use protocol_types::workspace::WorkspaceSearchBackend;
use protocol_wire::{
    DocumentCloseResponse, DocumentCreateResponse, DocumentEditResponse, DocumentEncoding,
    DocumentHistoryResponse, DocumentId, DocumentOpenResponse, DocumentSaveResponse, ErrorCode,
    EventBody, EventEnvelope, EventSequence, FORBIDDEN, FileTreeEntry, FileTreeKind,
    FileTreeResponse, INTERNAL, INVALID_PATH, INVALID_REQUEST, NOT_FOUND, ProtocolError,
    RequestBody, RequestEnvelope, ResponseBody, ResponseEnvelope, Revision, SessionId,
    SnapshotResponse, UNSUPPORTED, WorkspaceCloseResponse, WorkspaceConnectResponse, WorkspaceId,
    WorkspaceIdentitySnapshot, WorkspaceListResponse, WorkspaceRelativePath, WorkspaceSnapshot,
    WorkspaceSummary,
};

use crate::{BackendStateError, WorkspaceEntryKind, WorkspaceFileBackend, WorkspacePathResolver};

mod access;
mod document;
mod event;
mod lifecycle;
mod session;
mod view;
mod workspace;

pub(crate) use event::{EventJournal, require_revision};
pub(crate) use workspace::PreparedWorkspaceSearch;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendSession {
    pub session_id: SessionId,
    pub workspace_id: WorkspaceId,
    list_user_workspaces: bool,
}

impl BackendSession {
    pub fn new(session_id: SessionId, workspace_id: WorkspaceId) -> Self {
        Self {
            session_id,
            workspace_id,
            list_user_workspaces: false,
        }
    }

    /// 認証境界が明示的に許可した場合だけWorkspace一覧を広げる。
    pub fn with_user_workspace_listing(mut self, allowed: bool) -> Self {
        self.list_user_workspaces = allowed;
        self
    }
}

pub struct WorkspaceRegistration {
    pub workspace_id: WorkspaceId,
    pub name: String,
    pub root: PathBuf,
    pub files: Arc<dyn WorkspaceFileBackend>,
    /// Workspace の検索 backend。未指定の Host は `workspace.search` を unsupported にする。
    pub search: Option<Arc<dyn WorkspaceSearchBackend>>,
    /// Host が spawn したプロセスのレジストリ。
    pub processes: Option<Arc<dyn protocol_types::process::ProcessRegistry>>,
    pub workbench_persistence: Option<Arc<dyn crate::WorkbenchPersistence>>,
    /// Document の編集権を無操作で解放するまでの時間。`None` は既定値。
    pub document_owner_idle_timeout: Option<std::time::Duration>,
    pub(crate) workbench_initial: protocol_types::workbench::VersionedViewState,
}

impl WorkspaceRegistration {
    pub fn new(
        workspace_id: WorkspaceId,
        name: impl Into<String>,
        root: PathBuf,
        files: Arc<dyn WorkspaceFileBackend>,
    ) -> Self {
        Self {
            workspace_id,
            name: name.into(),
            root,
            files,
            search: None,
            processes: None,
            workbench_persistence: None,
            document_owner_idle_timeout: None,
            workbench_initial: protocol_types::workbench::VersionedViewState::default(),
        }
    }

    /// Workspace の検索 backend を設定する。未設定なら検索要求は unsupported。
    pub fn with_search(mut self, search: Arc<dyn WorkspaceSearchBackend>) -> Self {
        self.search = Some(search);
        self
    }

    /// Document の編集権を無操作で解放するまでの時間を変更する（テスト・設定用）。
    pub fn with_document_owner_idle_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.document_owner_idle_timeout = Some(timeout);
        self
    }

    pub fn with_processes(
        mut self,
        processes: Arc<dyn protocol_types::process::ProcessRegistry>,
    ) -> Self {
        self.processes = Some(processes);
        self
    }
    pub fn with_workbench_persistence(
        mut self,
        persistence: Arc<dyn crate::WorkbenchPersistence>,
    ) -> Self {
        self.workbench_persistence = Some(persistence);
        self
    }
}

pub struct BackendState {
    removing_worktrees: HashSet<PathBuf>,
    resources: Arc<crate::ResourceGuard>,
    active_operations: HashMap<WorkspaceId, usize>,
    workspaces: HashMap<WorkspaceId, WorkspaceState>,
    connected_sessions: HashMap<SessionId, WorkspaceId>,
    /// 拡張イベントの発行を許す、導入済み・有効化済みの拡張 ID。
    ///
    /// Host の起動時に確定し、以後は Host の再起動まで変えない。
    extension_publishers: HashSet<String>,
    next_document_id: u64,
    document_epoch: u128,
}

/// 拡張イベントの topic の上限。dispatch の操作名と同じ長さの予算。
pub(crate) const MAX_EXTENSION_TOPIC_BYTES: usize = 256;

pub(crate) struct DispatchOutcome {
    pub(crate) response: ResponseEnvelope,
    pub(crate) events: Vec<PublishedEvent>,
}

pub(crate) struct PublishedEvent {
    pub(crate) workspace_id: WorkspaceId,
    pub(crate) event: EventEnvelope,
}

pub(crate) struct PreparedWorkspaceOperation {
    operations: Arc<Mutex<crate::operations::WorkspaceOperations>>,
    root: PathBuf,
    operation: protocol_wire::WorkspaceOperation,
}

impl PreparedWorkspaceOperation {
    pub(crate) fn execute(
        self,
    ) -> Result<protocol_wire::WorkspaceOperationResponse, BackendStateError> {
        self.operations
            .lock()
            .map_err(|_| BackendStateError::Operation("Workspace operation unavailable".into()))?
            .execute(self.operation, &self.root)
    }
}

/// Workspace root のディレクトリ名。root 自体が名前を持たない場合も空にしない。
fn root_name(root: &std::path::Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| root.to_string_lossy().trim().to_owned())
}

/// 溜まった通知を1回にまとめる。監視が切れた場合も再同期を促す。
fn take_changed(slot: &mut Option<std::sync::mpsc::Receiver<()>>) -> bool {
    let Some(receiver) = slot.take() else {
        return false;
    };
    let mut changed = false;
    let mut disconnected = false;
    loop {
        match receiver.try_recv() {
            Ok(()) => changed = true,
            Err(std::sync::mpsc::TryRecvError::Empty) => break,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                changed = true;
                disconnected = true;
                break;
            }
        }
    }
    if !disconnected {
        *slot = Some(receiver);
    }
    changed
}

struct WorkspaceState {
    workbench: protocol_types::workbench::VersionedViewState,
    view: view::SessionViewState,
    summary: WorkspaceSummary,
    identity: WorkspaceIdentitySnapshot,
    resolver: WorkspacePathResolver,
    files: Arc<dyn WorkspaceFileBackend>,
    search: Option<Arc<dyn WorkspaceSearchBackend>>,
    documents: DocumentRegistry,
    operations: Arc<Mutex<crate::operations::WorkspaceOperations>>,
    events: EventJournal,
    file_changes: Option<std::sync::mpsc::Receiver<()>>,
}

impl WorkspaceState {
    fn new(registration: WorkspaceRegistration) -> Result<Self, BackendStateError> {
        if !registration.workbench_initial.is_consistent() {
            return Err(BackendStateError::InvalidWorkbench);
        }
        if let Some(view) = &registration.workbench_initial.view {
            workbench_state::validate_workspace(view, &registration.workspace_id)?;
        }
        // 監視は状態の正本ではなく、変更のきっかけだけを Runtime へ渡す。
        let file_changes = registration.files.changes();
        let documents = match registration.document_owner_idle_timeout {
            Some(timeout) => DocumentRegistry::new().with_owner_idle_timeout(timeout),
            None => DocumentRegistry::new(),
        };
        let identity = WorkspaceIdentitySnapshot {
            workspace_id: registration.workspace_id.clone(),
            name: registration.name.clone(),
            root_name: root_name(&registration.root),
        };
        Ok(Self {
            workbench: registration.workbench_initial,
            view: view::SessionViewState::default(),
            summary: WorkspaceSummary {
                workspace_id: registration.workspace_id.clone(),
                name: registration.name,
            },
            identity,
            resolver: WorkspacePathResolver::new(registration.root)?,
            files: registration.files,
            search: registration.search,
            documents,
            operations: Arc::new(Mutex::new(crate::operations::WorkspaceOperations::new(
                registration.processes,
                &registration.workspace_id,
            ))),
            events: EventJournal::default(),
            file_changes,
        })
    }

    fn require_attached_document_mut(
        &mut self,
        session: &BackendSession,
        document_id: &DocumentId,
    ) -> Result<&mut DocumentResource, BackendStateError> {
        Ok(self
            .documents
            .require_attached_mut(&session.session_id, document_id)?)
    }

    fn publish(&mut self, body: EventBody) -> Result<PublishedEvent, BackendStateError> {
        let event = self.events.push(body)?;
        Ok(PublishedEvent {
            workspace_id: self.summary.workspace_id.clone(),
            event,
        })
    }
}

pub(crate) fn protocol_error(error: BackendStateError) -> ProtocolError {
    if let BackendStateError::Operation(message) = &error {
        let mut error = ProtocolError::new(ErrorCode::try_new(INTERNAL).expect("valid code"));
        error.detail = Some(message.clone());
        return error;
    }
    if matches!(&error, BackendStateError::DocumentNotOwner) {
        return ProtocolError::new(ErrorCode::try_new(INVALID_REQUEST).expect("valid code"))
            .with_detail("他のClientが編集中です");
    }
    if let BackendStateError::Document(ref document) = error
        && document.kind() == ::protocol_types::document::DocumentErrorKind::Conflict
    {
        return ProtocolError::new(ErrorCode::try_new("document_conflict").expect("valid code"));
    }
    if let BackendStateError::RevisionConflict(conflict) = error {
        return ProtocolError::revision_conflict(conflict);
    }
    let code = match error {
        BackendStateError::WorkspaceNotFound
        | BackendStateError::DocumentNotFound
        | BackendStateError::UnknownExtension => NOT_FOUND,
        BackendStateError::InvalidExtensionEvent | BackendStateError::InvalidSearchQuery => {
            INVALID_REQUEST
        }
        BackendStateError::WorkspaceDenied | BackendStateError::DocumentNotAttached => FORBIDDEN,
        BackendStateError::DocumentNotOwner => INVALID_REQUEST,
        BackendStateError::WorkspaceNotConnected
        | BackendStateError::DuplicateWorkspace
        | BackendStateError::Document(_)
        | BackendStateError::InvalidWorkbench => INVALID_REQUEST,
        BackendStateError::Path(_) => INVALID_PATH,
        BackendStateError::CounterOverflow
        | BackendStateError::Search
        | BackendStateError::Operation(_) => INTERNAL,
        BackendStateError::Unsupported => UNSUPPORTED,
        BackendStateError::RevisionConflict(_) => unreachable!("handled above"),
    };
    ProtocolError::new(ErrorCode::try_new(code).expect("built-in error code must be valid"))
}

fn canonical_document_path(
    resolver: &WorkspacePathResolver,
    absolute: &std::path::Path,
) -> Result<WorkspaceRelativePath, BackendStateError> {
    let relative = absolute
        .strip_prefix(resolver.root())
        .map_err(|_| crate::PathSecurityError::WorkspaceEscape)?;
    let relative = relative
        .to_str()
        .ok_or(crate::PathSecurityError::InvalidEntry)?;
    WorkspaceRelativePath::parse(relative.replace('\\', "/"))
        .map_err(|_| crate::PathSecurityError::InvalidEntry.into())
}

#[cfg(test)]
mod tests {
    use super::{root_name, take_changed};
    use std::sync::mpsc;

    #[test]
    fn root_name_uses_the_last_directory_and_never_becomes_empty() {
        assert_eq!(root_name(std::path::Path::new("repo")), "repo");
        assert_eq!(root_name(std::path::Path::new("nested/repo")), "repo");
        assert_eq!(root_name(std::path::Path::new("/")), "/");
    }

    #[test]
    fn take_changed_coalesces_notifications_and_keeps_the_receiver() {
        let (sender, receiver) = mpsc::sync_channel(2);
        let mut slot = Some(receiver);
        assert!(!take_changed(&mut slot));
        sender.send(()).unwrap();
        sender.send(()).unwrap();
        assert!(take_changed(&mut slot), "溜まった通知を 1 回にまとめる");
        assert!(slot.is_some(), "監視は継続する");
        assert!(!take_changed(&mut slot));
    }

    #[test]
    fn take_changed_resyncs_when_the_watcher_disconnects() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut slot = Some(receiver);
        drop(sender);
        assert!(take_changed(&mut slot), "切断時は再同期が必要");
        assert!(slot.is_none(), "切断した購読は破棄する");
    }
}
