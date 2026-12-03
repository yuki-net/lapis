use super::*;
use std::path::PathBuf;

use protocol_types::document::DocumentError;

impl EditorSession {
    pub fn save_document(&mut self) -> Result<DocumentAction, DocumentError> {
        let path = if let Some(path) = self.required_document()?.document.path() {
            path.to_owned()
        } else {
            let Some(path) = self.file_dialog.choose_save_path(&self.display_name()) else {
                return Ok(DocumentAction::Cancelled);
            };
            path
        };

        let open = self.required_document()?;
        let target = if open.document.path().is_none() {
            Some(path)
        } else {
            None
        };
        let result = self
            .document_connection
            .save(&open.id, open.document.revision(), target);
        let cache = self.refresh_after_error(result)?;
        self.required_document_mut()?.update(cache);
        self.persist_best_effort();
        Ok(DocumentAction::Completed)
    }

    pub fn save_document_to(&mut self, path: PathBuf) -> Result<(), DocumentError> {
        let open = self.required_document()?;
        let result = self
            .document_connection
            .save(&open.id, open.document.revision(), Some(path));
        let cache = self.refresh_after_error(result)?;
        self.required_document_mut()?.update(cache);
        self.persist_best_effort();
        Ok(())
    }

    pub fn save_document_as(&mut self) -> Result<DocumentAction, DocumentError> {
        let Some(path) = self.file_dialog.choose_save_path(&self.display_name()) else {
            return Ok(DocumentAction::Cancelled);
        };
        self.save_document_to(path)?;
        Ok(DocumentAction::Completed)
    }

    pub fn reload_active_from_disk(&mut self) -> Result<(), DocumentError> {
        let open = self.required_document()?;
        let result = self
            .document_connection
            .reload(&open.id, open.document.revision());
        let cache = self.refresh_after_error(result)?;
        self.required_document_mut()?.update(cache);
        self.persist_best_effort();
        Ok(())
    }

    pub fn poll_external_changes(&mut self) -> Vec<(DocumentId, ExternalChange)> {
        let mut changes = Vec::new();
        for open in &mut self.documents {
            let cache = match self.document_connection.attach(&open.id) {
                Ok(value) => value,
                Err(_) => continue,
            };
            if cache.external_change != open.external_change
                || cache.document != open.document
                || cache.can_undo != open.can_undo
                || cache.can_redo != open.can_redo
            {
                changes.push((open.id.clone(), cache.external_change));
            }
            open.update(cache);
        }
        changes
    }

    pub(super) fn required_document(&self) -> Result<&OpenDocument, DocumentError> {
        self.active_document()
            .ok_or_else(|| DocumentError::io("開いている文書がありません"))
    }

    pub(super) fn required_document_mut(&mut self) -> Result<&mut OpenDocument, DocumentError> {
        self.active_document_mut()
            .ok_or_else(|| DocumentError::io("開いている文書がありません"))
    }

    pub(super) fn active_document(&self) -> Option<&OpenDocument> {
        self.active.and_then(|index| self.documents.get(index))
    }

    pub(super) fn active_document_mut(&mut self) -> Option<&mut OpenDocument> {
        self.active.and_then(|index| self.documents.get_mut(index))
    }

    pub(super) fn change_history(&mut self, undo: bool) -> bool {
        let Some(open) = self.active_document() else {
            return false;
        };
        let revision = open.document.revision();
        let result = self.document_connection.history(&open.id, revision, undo);
        match self.refresh_after_error(result) {
            Ok(cache) => {
                let changed = cache.document.revision() != revision;
                if let Some(open) = self.active_document_mut() {
                    open.update(cache);
                }
                self.persist_best_effort();
                changed
            }
            Err(error) => {
                self.restore_warning = Some(error.to_string());
                false
            }
        }
    }

    pub(super) fn refresh_after_error(
        &mut self,
        result: Result<DocumentCache, DocumentError>,
    ) -> Result<DocumentCache, DocumentError> {
        if result.is_err()
            && let Some(open) = self.active_document()
            && let Ok(cache) = self.document_connection.attach(&open.id)
            && let Some(open) = self.active_document_mut()
        {
            open.update(cache);
        }
        result
    }
}
