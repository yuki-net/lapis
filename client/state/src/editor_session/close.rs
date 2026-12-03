use super::*;
use protocol_types::document::DocumentError;
use protocol_types::editor_core::DocumentId;

impl EditorSession {
    pub fn close_document(
        &mut self,
        id: &DocumentId,
        disposition: DocumentCloseDisposition,
    ) -> Result<bool, DocumentError> {
        let Some(index) = self.documents.iter().position(|open| &open.id == id) else {
            return Ok(false);
        };
        // 確認後の変更にDiscardの承認を流用しない。
        let current = self.document_connection.attach(id)?;
        let expected = self.documents[index].document.revision();
        self.documents[index].update(current);
        if self.documents[index].document.revision() != expected {
            self.persist_best_effort();
            return Err(DocumentError::conflict("確認後に文書が変更されました"));
        }
        if self.documents[index].document.is_dirty()
            && disposition == DocumentCloseDisposition::PreserveChanges
        {
            return Err(DocumentError::conflict(
                "未保存の文書は確認なしに閉じられません",
            ));
        }
        if disposition == DocumentCloseDisposition::DiscardChanges
            && self.documents[index].document.is_dirty()
        {
            match self
                .document_connection
                .discard(id, self.documents[index].document.revision())
            {
                Ok(cache) => self.documents[index].update(cache),
                Err(error) => {
                    if let Ok(cache) = self.document_connection.attach(id) {
                        self.documents[index].update(cache);
                        self.persist_best_effort();
                    }
                    return Err(error);
                }
            }
        }
        if let Err(error) = self.document_connection.close(id) {
            // 応答不明のcloseを成功と推測せず、残す意図で再attachする。
            if let Ok(cache) = self.document_connection.attach(id) {
                self.documents[index].update(cache);
            }
            return Err(error);
        }
        let was_active = self.active == Some(index);
        self.documents.remove(index);
        self.active = if self.documents.is_empty() {
            None
        } else if was_active {
            Some(index.min(self.documents.len() - 1))
        } else {
            self.active
                .map(|active| active.saturating_sub(usize::from(active > index)))
        };
        self.persist_best_effort();
        Ok(true)
    }

    /// 全判断を検証してから順番に閉じる。失敗時も確認済みcloseを返す。
    /// Close段階の失敗IDは応答不明を含む。再attach・再確認してから再試行する。
    pub fn close_documents(
        &mut self,
        documents: &[(
            DocumentId,
            DocumentCloseDisposition,
            protocol_types::document::Revision,
        )],
    ) -> Result<DocumentCloseProgress, DocumentCloseFailure> {
        let mut progress = DocumentCloseProgress::default();
        for (index, decision) in documents.iter().enumerate() {
            if let Err(error) = self.validate_document_closes(std::slice::from_ref(decision)) {
                return Err(DocumentCloseFailure {
                    progress,
                    failed: Some(decision.0.clone()),
                    remaining: documents
                        .iter()
                        .enumerate()
                        .filter(|(other, _)| *other != index)
                        .map(|(_, (id, _, _))| id.clone())
                        .collect(),
                    stage: DocumentCloseStage::Validation,
                    error,
                });
            }
        }
        for (index, (id, disposition, revision)) in documents.iter().enumerate() {
            // 事前検証後の変更にもDiscardの承認を流用しない。
            let result = self
                .validate_document_closes(&[(id.clone(), *disposition, *revision)])
                .and_then(|()| self.close_document(id, *disposition));
            match result {
                Ok(true) => progress.closed.push(id.clone()),
                Ok(false) => {}
                Err(error) => {
                    return Err(DocumentCloseFailure {
                        progress,
                        failed: Some(id.clone()),
                        remaining: documents[index + 1..]
                            .iter()
                            .map(|(id, _, _)| id.clone())
                            .collect(),
                        stage: DocumentCloseStage::Close,
                        error,
                    });
                }
            }
        }
        if let Err(error) = self.persist_documents() {
            return Err(DocumentCloseFailure {
                progress,
                failed: None,
                remaining: Vec::new(),
                stage: DocumentCloseStage::Persistence,
                error: DocumentError::io(error.to_string()),
            });
        }
        Ok(progress)
    }

    /// Checks approved revisions and refreshes matching open-document caches without closing tabs.
    ///
    /// Each tuple supplies a document ID, approved disposition, and expected revision.
    /// Returns a conflict if a revision changed or a dirty document would be closed
    /// with `PreserveChanges`. Attachment errors propagate. Caches refreshed before
    /// an error remain updated; this method does not save or discard changes.
    pub fn validate_document_closes(
        &mut self,
        documents: &[(
            DocumentId,
            DocumentCloseDisposition,
            protocol_types::document::Revision,
        )],
    ) -> Result<(), DocumentError> {
        for (id, disposition, revision) in documents {
            if !self.documents.iter().any(|open| &open.id == id) {
                return Err(DocumentError::conflict("対象文書は既に閉じられています"));
            }
            let current = self.document_connection.attach(id)?;
            if current.document.revision() != *revision {
                return Err(DocumentError::conflict("確認後に文書が変更されました"));
            }
            if current.document.is_dirty()
                && *disposition == DocumentCloseDisposition::PreserveChanges
            {
                return Err(DocumentError::conflict("未保存の文書を保持します"));
            }
            if let Some(open) = self.documents.iter_mut().find(|open| &open.id == id) {
                open.update(current);
            }
        }
        Ok(())
    }
}
