use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use crate::text::{Position, TextBuffer, TextEdit};

use super::codec::{decode_text, encode_text};
use super::error::DocumentError;
use super::model::{Encoding, ExternalChange, FileData, FileFingerprint, Revision};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    path: Option<PathBuf>,
    text: TextBuffer,
    encoding: Encoding,
    revision: Revision,
    /// 保存済み内容から変更されているか。`revision` の値域とは独立に管理する。
    dirty: bool,
    saved_fingerprint: Option<FileFingerprint>,
}

impl Document {
    pub fn from_snapshot(
        path: Option<PathBuf>,
        content: String,
        encoding: Encoding,
        revision: Revision,
        dirty: bool,
    ) -> Self {
        Self {
            path,
            text: TextBuffer::from_string(content),
            encoding,
            revision,
            dirty,
            saved_fingerprint: None,
        }
    }

    pub fn reload(&mut self, data: FileData) -> Result<(), DocumentError> {
        let (content, encoding) = decode_text(&data.bytes)?;
        self.text = TextBuffer::from_string(content);
        self.encoding = encoding;
        self.revision = self.revision.next();
        self.dirty = false;
        self.saved_fingerprint = Some(data.fingerprint);
        Ok(())
    }
    pub fn discard(&mut self, saved: Option<FileData>) -> Result<(), DocumentError> {
        if let Some(saved) = saved {
            return self.reload(saved);
        }
        if self.saved_fingerprint.is_some() {
            return Err(DocumentError::conflict(
                "保存済み内容を読み込めないため未保存変更を保持します",
            ));
        }
        self.path = None;
        self.text = TextBuffer::new();
        self.encoding = Encoding::Utf8;
        self.revision = self.revision.next();
        self.dirty = false;
        Ok(())
    }

    pub fn new() -> Self {
        Self {
            path: None,
            text: TextBuffer::new(),
            encoding: Encoding::Utf8,
            revision: Revision::default(),
            dirty: false,
            saved_fingerprint: None,
        }
    }

    pub fn from_file(path: PathBuf, data: FileData) -> Result<Self, DocumentError> {
        let (content, encoding) = decode_text(&data.bytes)?;
        let revision = Revision::new(1);
        Ok(Self {
            path: Some(path),
            text: TextBuffer::from_string(content),
            encoding,
            revision,
            dirty: false,
            saved_fingerprint: Some(data.fingerprint),
        })
    }

    /// まだ保存されていない、保存先を持つ新規Documentを作る。
    pub fn draft(path: PathBuf, content: String, encoding: Encoding) -> Self {
        Self {
            path: Some(path),
            text: TextBuffer::from_string(content),
            encoding,
            revision: Revision::new(1),
            dirty: true,
            saved_fingerprint: None,
        }
    }

    pub fn len_chars(&self) -> usize {
        self.text.len_chars()
    }

    pub fn len_bytes(&self) -> usize {
        self.text.len_bytes()
    }

    pub fn len_lines(&self) -> usize {
        self.text.len_lines()
    }

    pub fn contains_crlf(&self) -> bool {
        self.text.contains_crlf()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn content_for_save(&self) -> String {
        self.text.to_contiguous_string()
    }

    pub fn line(&self, line: usize) -> Option<String> {
        self.text.line(line)
    }

    pub fn slice_chars(&self, range: Range<usize>) -> Result<String, DocumentError> {
        self.text.slice_chars(range).map_err(DocumentError::from)
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn saved_fingerprint(&self) -> Option<&FileFingerprint> {
        self.saved_fingerprint.as_ref()
    }

    pub fn char_to_byte(&self, char_index: usize) -> Result<usize, DocumentError> {
        self.text
            .char_to_byte(char_index)
            .map_err(DocumentError::from)
    }

    pub fn byte_to_char(&self, byte_index: usize) -> Result<usize, DocumentError> {
        self.text
            .byte_to_char(byte_index)
            .map_err(DocumentError::from)
    }

    pub fn char_to_position(&self, char_index: usize) -> Result<Position, DocumentError> {
        self.text
            .char_to_position(char_index)
            .map_err(DocumentError::from)
    }

    pub fn position_to_char(&self, position: Position) -> Result<usize, DocumentError> {
        self.text
            .position_to_char(position)
            .map_err(DocumentError::from)
    }

    pub fn char_to_utf16_offset(&self, char_index: usize) -> Result<usize, DocumentError> {
        self.text
            .char_to_utf16_offset(char_index)
            .map_err(DocumentError::from)
    }

    pub fn utf16_offset_to_char(&self, offset: usize) -> Result<usize, DocumentError> {
        self.text
            .utf16_offset_to_char(offset)
            .map_err(DocumentError::from)
    }

    pub fn replace_char_range(
        &mut self,
        range: Range<usize>,
        replacement: &str,
    ) -> Result<bool, DocumentError> {
        let changed = self
            .text
            .replace_char_range(range, replacement)
            .map_err(DocumentError::from)?;
        if changed {
            self.revision = self.revision.next();
            self.dirty = true;
        }
        Ok(changed)
    }

    pub fn apply_transaction(&mut self, edits: Vec<TextEdit>) -> Result<bool, DocumentError> {
        let changed = self
            .text
            .apply_transaction(edits)
            .map_err(DocumentError::from)?;
        if changed {
            self.revision = self.revision.next();
            self.dirty = true;
        }
        Ok(changed)
    }

    pub fn undo(&mut self) -> bool {
        if self.text.undo() {
            self.revision = self.revision.next();
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if self.text.redo() {
            self.revision = self.revision.next();
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn can_undo(&self) -> bool {
        self.text.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.text.can_redo()
    }

    pub fn find(&self, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
        self.text.find(query, case_sensitive)
    }

    pub fn encoded_bytes(&self) -> Vec<u8> {
        encode_text(&self.text.to_contiguous_string(), self.encoding)
    }

    pub fn mark_saved(&mut self, path: PathBuf, fingerprint: FileFingerprint) {
        self.path = Some(path);
        self.dirty = false;
        self.saved_fingerprint = Some(fingerprint);
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn display_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("Untitled")
            .to_owned()
    }

    pub fn external_change(&self, actual: Option<&FileFingerprint>) -> ExternalChange {
        match (&self.saved_fingerprint, actual) {
            (Some(_), None) => ExternalChange::Deleted,
            (Some(expected), Some(actual)) if expected != actual => ExternalChange::Modified,
            _ => ExternalChange::Unchanged,
        }
    }

    /// 保存済みのファイル fingerprint を持つか。
    pub fn has_saved_fingerprint(&self) -> bool {
        self.saved_fingerprint.is_some()
    }

    /// 内容を読まずに取得したメタデータで外部変更を判定する。
    pub fn external_change_metadata(&self, actual: Option<(u64, Option<u128>)>) -> ExternalChange {
        match (&self.saved_fingerprint, actual) {
            (Some(_), None) => ExternalChange::Deleted,
            (Some(expected), Some((byte_len, modified_nanos))) => {
                let modified = expected.modified_nanos != modified_nanos
                    && (expected.modified_nanos.is_some() || modified_nanos.is_some());
                if expected.byte_len != byte_len || modified {
                    ExternalChange::Modified
                } else {
                    ExternalChange::Unchanged
                }
            }
            (None, _) => ExternalChange::Unchanged,
        }
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}
