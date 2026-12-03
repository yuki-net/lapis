use super::*;
use protocol_types::document::{
    Document, DocumentCache, DocumentConnection, DocumentError, Encoding, ExternalChange, Position,
    Revision,
};
use protocol_types::editor_core::{DocumentId, WorkspaceId};
use protocol_types::workspace::{FileEntry, WorkspaceError, WorkspaceIdentity};
use std::{path::Path, path::PathBuf, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentTab {
    pub id: DocumentId,
    pub display_name: String,
    pub path: Option<PathBuf>,
    pub dirty: bool,
    pub external_change: ExternalChange,
    pub encoding: Encoding,
    pub active: bool,
}

struct OpenDocument {
    id: DocumentId,
    document: Document,
    external_change: ExternalChange,
    view: DocumentViewState,
    can_undo: bool,
    can_redo: bool,
    owner: Option<protocol_types::editor_core::SessionId>,
    is_owner: bool,
}

impl OpenDocument {
    fn from_cache(cache: DocumentCache, view: DocumentViewState) -> Self {
        Self {
            id: cache.id,
            document: cache.document,
            external_change: cache.external_change,
            can_undo: cache.can_undo,
            can_redo: cache.can_redo,
            owner: cache.owner,
            is_owner: cache.is_owner,
            view,
        }
    }

    fn update(&mut self, cache: DocumentCache) {
        self.document = cache.document;
        self.external_change = cache.external_change;
        self.can_undo = cache.can_undo;
        self.can_redo = cache.can_redo;
        self.owner = cache.owner;
        self.is_owner = cache.is_owner;
    }
}

/// 一括closeの確認済み進捗。永続化失敗でも閉鎖済みIDを保持する。
#[derive(Debug, Default)]
pub struct DocumentCloseProgress {
    pub closed: Vec<DocumentId>,
}

#[derive(Debug)]
pub struct DocumentCloseFailure {
    pub progress: DocumentCloseProgress,
    pub failed: Option<DocumentId>,
    pub remaining: Vec<DocumentId>,
    pub stage: DocumentCloseStage,
    pub error: DocumentError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentCloseStage {
    Validation,
    Close,
    Persistence,
}

impl std::fmt::Display for DocumentCloseFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stage = match self.stage {
            DocumentCloseStage::Validation => "確認",
            DocumentCloseStage::Close => "閉鎖",
            DocumentCloseStage::Persistence => "保存",
        };
        let target = self.failed.as_ref().map_or("なし", |id| id.as_str());
        let closed = if self.progress.closed.is_empty() {
            "なし".to_string()
        } else {
            self.progress
                .closed
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        write!(
            f,
            "{stage}段階で失敗しました（対象: {target}、閉鎖済み: {closed}）: {}",
            self.error
        )
    }
}

impl std::error::Error for DocumentCloseFailure {}

/// Host の identity から Workspace の表示名を決める。
///
/// identity を取得できなかった場合は `None` を返す。Remote の root は Host の
/// 実ディレクトリではなく profile の label から作る仮想パスなので、取得失敗時に
/// root から名前を推測すると接続先と無関係な名前を表示してしまう。
fn unix_time_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn workspace_display_name(
    identity: Result<Option<WorkspaceIdentity>, WorkspaceError>,
    root: &Path,
) -> Option<String> {
    match identity {
        Ok(Some(identity)) => Some(identity.display_name().trim().to_owned()),
        // identity を返さない接続先だけ root のディレクトリ名へ退避する。
        Ok(None) => Some(
            root.file_name()
                .and_then(|name| name.to_str())
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or_default()
                .to_owned(),
        ),
        Err(_) => None,
    }
}

/// UIからDocumentと外部I/Oを分離する、複数文書Workspace編集セッション。
pub struct EditorSession {
    documents: Vec<OpenDocument>,
    active: Option<usize>,
    workspace_root: Option<PathBuf>,
    workspace_restore_root: Option<PathBuf>,
    workspace_id: Option<WorkspaceId>,
    workspace_name: String,
    file_tree: Vec<FileEntry>,
    pub(crate) document_connection: Arc<dyn DocumentConnection>,
    pub(crate) repository: Arc<dyn WorkspaceRepository>,
    file_dialog: Arc<dyn WorkspaceDialog>,
    state_repository: Arc<dyn WorkspaceStateRepository>,
    restore_warning: Option<String>,
}

mod close;
mod document;
mod restore;
mod save;
mod session;
mod workspace;
