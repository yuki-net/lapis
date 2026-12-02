use std::{error::Error, fmt, path::Path};

use crate::text::TextError;

use super::model::{FileData, FileFingerprint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentErrorKind {
    Io,
    InvalidEncoding,
    Conflict,
    InvalidRange,
}

/// ファイルI/Oや文字コードの失敗を外部実装固有の型から切り離す。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentError {
    kind: DocumentErrorKind,
    message: String,
}

impl DocumentError {
    pub fn new(kind: DocumentErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new(DocumentErrorKind::Io, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(DocumentErrorKind::Conflict, message)
    }

    pub const fn kind(&self) -> DocumentErrorKind {
        self.kind
    }
}

impl From<TextError> for DocumentError {
    fn from(error: TextError) -> Self {
        Self::new(DocumentErrorKind::InvalidRange, error.to_string())
    }
}

impl fmt::Display for DocumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for DocumentError {}

/// Document機能側が所有する永続化契約。
pub trait DocumentRepository: Send + Sync {
    fn read_file(&self, path: &Path) -> Result<FileData, DocumentError>;

    fn write_file(
        &self,
        path: &Path,
        content: &[u8],
        expected: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError>;

    fn fingerprint(&self, path: &Path) -> Result<Option<FileFingerprint>, DocumentError>;
}
