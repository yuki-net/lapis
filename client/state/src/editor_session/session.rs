use super::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use protocol_types::document::DocumentConnection;
use protocol_types::workspace::{FileEntry, WorkspaceError};

impl EditorSession {
    pub fn new(
        repository: Arc<dyn WorkspaceRepository>,
        file_dialog: Arc<dyn WorkspaceDialog>,
        state_repository: Arc<dyn WorkspaceStateRepository>,
        document_connection: Arc<dyn DocumentConnection>,
    ) -> Self {
        let mut session = Self::new_empty(
            repository,
            file_dialog,
            state_repository,
            document_connection,
        );
        if let Err(error) = session.restore() {
            session.restore_warning = Some(error.to_string());
        }
        if session.documents.is_empty() {
            session.new_document();
        }
        session
    }

    /// Creates a session for a new window without restoring a workspace or document.
    pub fn new_empty(
        repository: Arc<dyn WorkspaceRepository>,
        file_dialog: Arc<dyn WorkspaceDialog>,
        state_repository: Arc<dyn WorkspaceStateRepository>,
        document_connection: Arc<dyn DocumentConnection>,
    ) -> Self {
        Self {
            documents: Vec::new(),
            active: None,
            workspace_root: None,
            workspace_restore_root: None,
            workspace_id: None,
            workspace_name: "No Workspace".to_owned(),
            file_tree: Vec::new(),
            document_connection: document_connection.fork(),
            repository,
            file_dialog,
            state_repository,
            restore_warning: None,
        }
    }

    pub fn restore_warning(&self) -> Option<&str> {
        self.restore_warning.as_deref()
    }

    pub fn workspace_root(&self) -> Option<&Path> {
        self.workspace_root.as_deref()
    }

    pub fn workspace_path(
        &self,
        expected_root: &Path,
        input: &str,
    ) -> Result<PathBuf, WorkspaceError> {
        if self.workspace_root() != Some(expected_root) {
            return Err(WorkspaceError::new(
                "作業環境が切り替わりました。操作をやり直してください",
            ));
        }
        if input.is_empty()
            || Path::new(input)
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)))
        {
            return Err(WorkspaceError::new(
                "Workspace内の相対pathを指定してください",
            ));
        }
        Ok(expected_root.join(input))
    }

    pub fn workspace_id(&self) -> Option<&WorkspaceId> {
        self.workspace_id.as_ref()
    }

    pub fn workspace_name(&self) -> &str {
        &self.workspace_name
    }

    pub fn snapshot(&self) -> WorkspaceViewState {
        WorkspaceViewState {
            root: self
                .workspace_root
                .clone()
                .or_else(|| self.workspace_restore_root.clone()),
            open_documents: self
                .documents
                .iter()
                .map(|open| DocumentViewState {
                    document_id: Some(open.id.clone()),
                    path: open.document.path().map(Path::to_owned).unwrap_or_default(),
                    cursor_char: open.view.cursor_char,
                    selection_start: open.view.selection_start,
                    selection_end: open.view.selection_end,
                    scroll_x: open.view.scroll_x,
                    scroll_y: open.view.scroll_y,
                    draft_content: open
                        .document
                        .is_dirty()
                        .then(|| open.document.content_for_save()),
                })
                .collect(),
            active_path: self
                .active_document()
                .and_then(|open| open.document.path().map(Path::to_owned)),
            active_document_id: self.active_document_id().cloned(),
        }
    }

    pub fn file_tree(&self) -> &[FileEntry] {
        &self.file_tree
    }

    pub fn tabs(&self) -> Vec<DocumentTab> {
        self.documents
            .iter()
            .enumerate()
            .map(|(index, open)| DocumentTab {
                id: open.id.clone(),
                display_name: if open.document.path().is_none() {
                    format!("Untitled {}", open.id.as_str())
                } else {
                    open.document.display_name()
                },
                path: open.document.path().map(Path::to_owned),
                dirty: open.document.is_dirty(),
                external_change: open.external_change,
                encoding: open.document.encoding(),
                active: self.active == Some(index),
            })
            .collect()
    }

    pub fn active_document_id(&self) -> Option<&DocumentId> {
        self.active_document().map(|open| &open.id)
    }

    pub fn active_path(&self) -> Option<&Path> {
        self.active_document()?.document.path()
    }

    pub fn active_revision(&self) -> Revision {
        self.active_document()
            .map(|open| open.document.revision())
            .unwrap_or_default()
    }

    pub fn active_text(&self) -> Result<String, DocumentError> {
        let document = &self.required_document()?.document;
        document.slice_chars(0..document.len_chars())
    }

    pub fn display_name(&self) -> String {
        self.active_document()
            .map(|open| open.document.display_name())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    pub fn revision(&self) -> u64 {
        self.active_document()
            .map(|open| open.document.revision().number())
            .unwrap_or_default()
    }

    pub fn encoding(&self) -> Encoding {
        self.active_document()
            .map(|open| open.document.encoding())
            .unwrap_or_default()
    }

    pub fn is_dirty(&self) -> bool {
        self.active_document()
            .is_some_and(|open| open.document.is_dirty())
    }

    /// 共有の要否を判断する、開いている文書とアクティブ文書の署名。
    ///
    /// 共有するのはタブ構成とアクティブ文書だけで、カーソル移動では変化しない。
    pub fn tab_signature(&self) -> (Vec<DocumentId>, Option<DocumentId>) {
        (
            self.documents.iter().map(|open| open.id.clone()).collect(),
            self.active_document_id().cloned(),
        )
    }

    pub fn external_change(&self) -> ExternalChange {
        self.active_document()
            .map(|open| open.external_change)
            .unwrap_or(ExternalChange::Unchanged)
    }

    pub fn has_external_change(&self) -> bool {
        self.external_change() != ExternalChange::Unchanged
    }

    /// 編集権を持つ Session。`None` は未所有。
    pub fn active_owner(&self) -> Option<&protocol_types::editor_core::SessionId> {
        self.active_document()?.owner.as_ref()
    }

    pub fn active_is_owner(&self) -> bool {
        self.active_document().is_some_and(|open| open.is_owner)
    }

    /// 他の Session が編集権を持ち、編集できない状態か。
    pub fn active_is_read_only(&self) -> bool {
        self.active_document()
            .is_some_and(|open| open.owner.is_some() && !open.is_owner)
    }

    /// 編集権を取得する。他の Session が所有中なら奪う。
    pub fn claim_active(&mut self) -> Result<(), DocumentError> {
        let id = self
            .active_document()
            .map(|open| open.id.clone())
            .ok_or_else(|| DocumentError::io("文書が開かれていません"))?;
        let cache = self.document_connection.claim(&id)?;
        self.required_document_mut()?.update(cache);
        Ok(())
    }

    pub fn release_active(&mut self) -> Result<(), DocumentError> {
        let id = self
            .active_document()
            .map(|open| open.id.clone())
            .ok_or_else(|| DocumentError::io("文書が開かれていません"))?;
        let cache = self.document_connection.release(&id)?;
        self.required_document_mut()?.update(cache);
        Ok(())
    }

    pub fn len_chars(&self) -> usize {
        self.active_document()
            .map(|open| open.document.len_chars())
            .unwrap_or_default()
    }

    pub fn len_bytes(&self) -> usize {
        self.active_document()
            .map(|open| open.document.len_bytes())
            .unwrap_or_default()
    }

    pub fn len_lines(&self) -> usize {
        self.active_document()
            .map(|open| open.document.len_lines())
            .unwrap_or(1)
    }

    pub fn is_empty(&self) -> bool {
        self.active_document()
            .is_none_or(|open| open.document.is_empty())
    }

    pub fn line(&self, line: usize) -> Option<String> {
        self.active_document()?.document.line(line)
    }

    pub fn line_start_char(&self, line: usize) -> Result<usize, DocumentError> {
        self.required_document()?
            .document
            .position_to_char(Position::new(
                u32::try_from(line).map_err(|_| {
                    DocumentError::new(
                        protocol_types::document::DocumentErrorKind::InvalidRange,
                        "line index is too large",
                    )
                })?,
                0,
            ))
    }
}
