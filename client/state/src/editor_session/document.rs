use super::*;
use std::ops::Range;
use std::path::{Path, PathBuf};

use protocol_types::document::{DocumentError, Position};
use protocol_types::editor_core::DocumentId;
use protocol_types::workspace::WorkspaceError;

impl EditorSession {
    pub fn slice_chars(&self, range: Range<usize>) -> Result<String, DocumentError> {
        self.required_document()?.document.slice_chars(range)
    }

    pub fn char_to_byte(&self, char_index: usize) -> Result<usize, DocumentError> {
        self.required_document()?.document.char_to_byte(char_index)
    }

    pub fn byte_to_char(&self, byte_index: usize) -> Result<usize, DocumentError> {
        self.required_document()?.document.byte_to_char(byte_index)
    }

    pub fn char_to_position(&self, char_index: usize) -> Result<Position, DocumentError> {
        self.required_document()?
            .document
            .char_to_position(char_index)
    }

    pub fn position_to_char(&self, position: Position) -> Result<usize, DocumentError> {
        self.required_document()?
            .document
            .position_to_char(position)
    }

    pub fn char_to_utf16_offset(&self, char_index: usize) -> Result<usize, DocumentError> {
        self.required_document()?
            .document
            .char_to_utf16_offset(char_index)
    }

    pub fn utf16_offset_to_char(&self, offset: usize) -> Result<usize, DocumentError> {
        self.required_document()?
            .document
            .utf16_offset_to_char(offset)
    }

    pub fn replace_range(
        &mut self,
        range: Range<usize>,
        replacement: &str,
    ) -> Result<bool, DocumentError> {
        let open = self.required_document()?;
        if range.is_empty() && replacement.is_empty() {
            return Ok(false);
        }
        let old_revision = open.document.revision();
        let result = self
            .document_connection
            .edit(&open.id, old_revision, range, replacement);
        let cache = self.refresh_after_error(result)?;
        let changed = cache.document.revision() != old_revision;
        self.required_document_mut()?.update(cache);
        if changed {
            self.persist_best_effort();
        }
        Ok(changed)
    }

    pub fn undo(&mut self) -> bool {
        self.change_history(true)
    }

    pub fn redo(&mut self) -> bool {
        self.change_history(false)
    }

    pub fn can_undo(&self) -> bool {
        self.active_document().is_some_and(|open| open.can_undo)
    }

    pub fn can_redo(&self) -> bool {
        self.active_document().is_some_and(|open| open.can_redo)
    }

    pub fn find(&self, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
        self.active_document()
            .map(|open| open.document.find(query, case_sensitive))
            .unwrap_or_default()
    }

    pub fn active_view(&self) -> Option<&DocumentViewState> {
        self.active_document().map(|open| &open.view)
    }

    pub fn update_active_view(
        &mut self,
        selection: Range<usize>,
        cursor: usize,
        scroll_x: f32,
        scroll_y: f32,
    ) {
        if let Some(open) = self.active_document_mut() {
            open.view.selection_start = selection.start;
            open.view.selection_end = selection.end;
            open.view.cursor_char = cursor;
            open.view.scroll_x = scroll_x;
            open.view.scroll_y = scroll_y;
        }
        self.persist_best_effort();
    }

    pub fn new_document(&mut self) {
        let cache = match self.document_connection.create(self.workspace_root()) {
            Ok(cache) => cache,
            Err(error) => {
                self.restore_warning = Some(error.to_string());
                return;
            }
        };
        let id = cache.id.clone();
        let view = DocumentViewState {
            document_id: Some(id.clone()),
            ..DocumentViewState::default()
        };
        self.documents.push(OpenDocument::from_cache(cache, view));
        self.active = Some(self.documents.len() - 1);
        self.persist_best_effort();
    }
    pub fn open_path(&mut self, path: PathBuf) -> Result<(), DocumentError> {
        if let Some(index) = self
            .documents
            .iter()
            .position(|open| open.document.path() == Some(path.as_path()))
        {
            self.active = Some(index);
            self.persist_best_effort();
            return Ok(());
        }
        let cache = self.document_connection.open(&path)?;
        if let Some(index) = self.documents.iter().position(|open| open.id == cache.id) {
            self.documents[index].update(cache);
            self.active = Some(index);
            self.persist_best_effort();
            return Ok(());
        }
        let id = cache.id.clone();
        self.documents.push(OpenDocument::from_cache(
            cache,
            DocumentViewState {
                document_id: Some(id),
                path,
                ..DocumentViewState::default()
            },
        ));
        self.active = Some(self.documents.len() - 1);
        self.persist_best_effort();
        Ok(())
    }

    pub fn activate_document(&mut self, id: &DocumentId) -> bool {
        if !self.select_document_for_operation(id) {
            return false;
        }
        self.persist_best_effort();
        true
    }

    /// Host が共有した view を、開いているタブの構成とアクティブ文書だけへ反映する。
    ///
    /// 文書の内容・カーソル位置・スクロールは既に開いている文書では変更しない。
    /// 未保存の文書は共有側で閉じられていても破棄せず残す。適用できない文書
    /// （path を持たないuntitled など）は無視する。
    pub fn apply_shared_view(
        &mut self,
        view: &protocol_types::workbench::WorkspaceView,
    ) -> Result<(), WorkspaceError> {
        let Some(root) = self.workspace_root.clone() else {
            return Ok(());
        };
        if self.workspace_id.is_none() {
            return Ok(());
        }
        let mut slots: Vec<Option<OpenDocument>> = std::mem::take(&mut self.documents)
            .into_iter()
            .map(Some)
            .collect();
        let take = |slots: &mut Vec<Option<OpenDocument>>,
                    document_id: Option<&DocumentId>,
                    path: Option<&Path>| {
            slots.iter_mut().find_map(|slot| {
                let open = slot.as_ref()?;
                let matched = document_id.is_some_and(|id| &open.id == id)
                    || path.is_some_and(|path| open.document.path() == Some(path));
                matched.then(|| slot.take()).flatten()
            })
        };
        let mut documents = Vec::with_capacity(view.open_documents.len());
        for document in &view.open_documents {
            let path = document.path.as_ref().map(|path| root.join(path.as_str()));
            if let Some(open) = take(&mut slots, document.document_id.as_ref(), path.as_deref()) {
                documents.push(open);
                continue;
            }
            let Some(path) = path else {
                continue;
            };
            let Ok(cache) = self.document_connection.open(&path) else {
                continue;
            };
            let id = cache.id.clone();
            if let Some(open) = take(&mut slots, Some(&id), Some(&path)) {
                documents.push(open);
                continue;
            }
            documents.push(OpenDocument::from_cache(
                cache,
                DocumentViewState {
                    document_id: Some(id),
                    path,
                    ..DocumentViewState::default()
                },
            ));
        }
        let mut active = view
            .active_document_id
            .as_ref()
            .and_then(|id| documents.iter().position(|open| &open.id == id));
        if active.is_none() {
            // ID を共有しない Client（Web）のために、相対 path でも解決する。
            active = view.active_path.as_ref().and_then(|path| {
                let path = root.join(path.as_str());
                documents
                    .iter()
                    .position(|open| open.document.path() == Some(path.as_path()))
            });
        }
        if active.is_none() {
            active = self
                .active
                .and_then(|previous| slots.get(previous).and_then(Option::as_ref))
                .and_then(|open| documents.iter().position(|current| current.id == open.id));
        }
        // 未保存の文書は共有に含まれなくても破棄しない。保存されていない内容だけ残す。
        for slot in slots.into_iter().flatten() {
            if slot.document.is_dirty() {
                documents.push(slot);
            } else if let Err(error) = self.document_connection.close(&slot.id) {
                self.restore_warning = Some(error.to_string());
            }
        }
        if active.is_none() && !documents.is_empty() {
            active = Some(0);
        }
        self.documents = documents;
        self.active = active;
        self.persist_best_effort();
        Ok(())
    }

    /// Worker の操作対象だけを切り替える。表示状態の保存や文書 I/O は行わない。
    /// ユーザーによるタブ選択の保存には `activate_document` を使う。
    pub fn select_document_for_operation(&mut self, id: &DocumentId) -> bool {
        if self.active_document_id() == Some(id) {
            return true;
        }
        let Some(index) = self.documents.iter().position(|open| &open.id == id) else {
            return false;
        };
        self.active = Some(index);
        true
    }
}
