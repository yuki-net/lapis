use std::{
    error::Error,
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool, mpsc},
};

use crate::editor_core::{ProjectId, WorkspaceId};

mod path;
pub use path::{InvalidWorkspacePath, WorkspaceRelativePath};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceLocation {
    Local,
    Worktree { branch: String },
    Remote { authority: String },
    Container { name: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceCapabilities {
    pub files: bool,
    pub git: bool,
    pub terminal: bool,
    pub tasks: bool,
}

impl WorkspaceCapabilities {
    pub const fn local_files() -> Self {
        Self {
            files: true,
            git: false,
            terminal: false,
            tasks: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceLifecycle {
    Open,
    Disconnected,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub project_id: ProjectId,
    pub root: PathBuf,
    pub location: WorkspaceLocation,
    pub capabilities: WorkspaceCapabilities,
    pub lifecycle: WorkspaceLifecycle,
}

/// Host が保持する Workspace の identity。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceIdentity {
    pub id: WorkspaceId,
    pub name: String,
    /// Workspace root のディレクトリ名。name が空の場合の表示に使う。
    pub root_name: String,
}

impl WorkspaceIdentity {
    /// 表示に使う名前。Workspace 名が空なら root のディレクトリ名を使う。
    pub fn display_name(&self) -> &str {
        let name = self.name.trim();
        if name.is_empty() {
            self.root_name.trim()
        } else {
            name
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileEntryKind {
    Directory,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub relative_path: PathBuf,
    pub kind: FileEntryKind,
    pub depth: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub path: PathBuf,
    pub line: usize,
    pub utf8_column: usize,
    pub preview: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 検索失敗の分類。UI と送信元の接続状態を区別する。
pub enum SearchErrorKind {
    /// 検索処理そのものが失敗した。
    Failed,
    /// 接続先が検索を提供していない。
    Unsupported,
    /// Host に接続していない、または接続が切れた。
    Disconnected,
    /// ブラウザーがオフライン。
    Offline,
    /// Workspace の読み取り権限が無い。
    PermissionDenied,
    /// Client 側で検索をキャンセルした。
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchError {
    kind: SearchErrorKind,
    message: String,
}

impl SearchError {
    pub fn new(message: impl Into<String>) -> Self {
        Self::with_kind(SearchErrorKind::Failed, message)
    }

    pub fn with_kind(kind: SearchErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn disconnected(message: impl Into<String>) -> Self {
        Self::with_kind(SearchErrorKind::Disconnected, message)
    }

    pub fn offline(message: impl Into<String>) -> Self {
        Self::with_kind(SearchErrorKind::Offline, message)
    }

    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::with_kind(SearchErrorKind::PermissionDenied, message)
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::with_kind(SearchErrorKind::Cancelled, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::with_kind(SearchErrorKind::Unsupported, message)
    }

    pub fn kind(&self) -> SearchErrorKind {
        self.kind
    }
}

impl fmt::Display for SearchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for SearchError {}

pub trait WorkspaceSearchBackend: Send + Sync {
    fn search(
        &self,
        root: &Path,
        query: &str,
        cancelled: &AtomicBool,
    ) -> Result<Vec<SearchHit>, SearchError>;

    /// 同期で Host を待てない実装が、検索を開始して結果の receiver を返す。
    ///
    /// `Some` を返した実装では `search` は UI の実行経路に使われない。`None` を
    /// 返した場合は呼び出し側が `search` を worker thread で実行する。
    fn start_search(
        self: Arc<Self>,
        _root: PathBuf,
        _query: String,
        _cancelled: Arc<AtomicBool>,
    ) -> Option<mpsc::Receiver<Result<Vec<SearchHit>, SearchError>>> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceError {
    message: String,
}

impl WorkspaceError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for WorkspaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for WorkspaceError {}

pub trait WorkspaceRepository: Send + Sync {
    fn create_directory(&self, root: &Path, name: &str) -> Result<(), WorkspaceError>;
    fn list_tree(&self, root: &Path) -> Result<Vec<FileEntry>, WorkspaceError>;

    /// Host が保持する Workspace の identity を返す。
    ///
    /// 実装がない接続先では `None`。呼び出し側は root のディレクトリ名へ退避する。
    /// `Err` は取得失敗であり、root から名前を推測して表示してはならない。
    fn identity(&self, root: &Path) -> Result<Option<WorkspaceIdentity>, WorkspaceError> {
        let _ = root;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_location_does_not_change_its_identity() {
        let workspace = Workspace {
            id: WorkspaceId::new("workspace-1"),
            project_id: ProjectId::new("project-1"),
            root: PathBuf::from("repo"),
            location: WorkspaceLocation::Worktree {
                branch: "task/one".to_owned(),
            },
            capabilities: WorkspaceCapabilities::local_files(),
            lifecycle: WorkspaceLifecycle::Open,
        };
        assert_eq!(workspace.id.as_str(), "workspace-1");
        assert!(matches!(
            workspace.location,
            WorkspaceLocation::Worktree { .. }
        ));
    }

    #[test]
    fn search_errors_keep_their_classification() {
        assert_eq!(
            SearchError::disconnected("offline").kind(),
            SearchErrorKind::Disconnected
        );
        assert_eq!(
            SearchError::permission_denied("denied").kind(),
            SearchErrorKind::PermissionDenied
        );
        assert_eq!(
            SearchError::cancelled("cancelled").kind(),
            SearchErrorKind::Cancelled
        );
        assert_eq!(SearchError::new("failed").kind(), SearchErrorKind::Failed);
        assert_eq!(SearchError::new("failed").to_string(), "failed");
    }

    #[test]
    fn identity_display_name_uses_the_root_name_when_the_name_is_empty() {
        let identity = WorkspaceIdentity {
            id: WorkspaceId::new("workspace-1"),
            name: " ".to_owned(),
            root_name: "checkout".to_owned(),
        };
        assert_eq!(identity.display_name(), "checkout");
    }
}
