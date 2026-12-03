use std::{error::Error, fmt};

use protocol_types::document::DocumentError;
use protocol_wire::RevisionConflict;

use crate::PathSecurityError;

#[derive(Debug)]
pub enum BackendStateError {
    WorkspaceNotFound,
    DuplicateWorkspace,
    WorkspaceDenied,
    WorkspaceNotConnected,
    DocumentNotFound,
    DocumentNotAttached,
    DocumentNotOwner,
    InvalidWorkbench,
    RevisionConflict(RevisionConflict),
    Path(PathSecurityError),
    Document(DocumentError),
    CounterOverflow,
    Unsupported,
    /// 导入済み・有効化済みの拡張として登録されていない extension_id。
    UnknownExtension,
    /// 拡張イベントの topic など、要求の形式が不正。
    InvalidExtensionEvent,
    /// 検索語が上限を超えている。
    InvalidSearchQuery,
    /// 検索 backend が失敗した。
    Search,
    Operation(String),
}

impl fmt::Display for BackendStateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Operation(message) => formatter.write_str(message),
            Self::WorkspaceNotFound => formatter.write_str("workspace was not found"),
            Self::DuplicateWorkspace => formatter.write_str("workspace is already registered"),
            Self::WorkspaceDenied => formatter.write_str("workspace is not granted to session"),
            Self::WorkspaceNotConnected => formatter.write_str("workspace is not connected"),
            Self::DocumentNotFound => formatter.write_str("document was not found"),
            Self::DocumentNotAttached => formatter.write_str("document is not attached to session"),
            Self::DocumentNotOwner => formatter.write_str("document is owned by another session"),
            Self::InvalidWorkbench => formatter.write_str("invalid workbench state"),
            Self::RevisionConflict(_) => formatter.write_str("document revision conflicts"),
            Self::Path(error) => error.fmt(formatter),
            Self::Document(error) => error.fmt(formatter),
            Self::CounterOverflow => formatter.write_str("backend resource counter overflowed"),
            Self::Unsupported => formatter.write_str("request is not implemented by this service"),
            Self::UnknownExtension => formatter.write_str("extension is not installed and enabled"),
            Self::InvalidExtensionEvent => {
                formatter.write_str("extension event request is invalid")
            }
            Self::InvalidSearchQuery => formatter.write_str("search query is too long"),
            Self::Search => formatter.write_str("workspace search failed"),
        }
    }
}

impl Error for BackendStateError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Path(error) => Some(error),
            Self::Document(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PathSecurityError> for BackendStateError {
    fn from(error: PathSecurityError) -> Self {
        Self::Path(error)
    }
}

impl From<DocumentError> for BackendStateError {
    fn from(error: DocumentError) -> Self {
        Self::Document(error)
    }
}

impl From<crate::domain::workbench::WorkbenchStateError> for BackendStateError {
    fn from(_: crate::domain::workbench::WorkbenchStateError) -> Self {
        Self::InvalidWorkbench
    }
}

impl From<crate::domain::document::DocumentStateError> for BackendStateError {
    fn from(error: crate::domain::document::DocumentStateError) -> Self {
        match error {
            crate::domain::document::DocumentStateError::NotFound => Self::DocumentNotFound,
            crate::domain::document::DocumentStateError::NotAttached => Self::DocumentNotAttached,
        }
    }
}
