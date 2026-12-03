use super::*;
use protocol_types::workspace::WorkspaceError;

impl EditorSession {
    pub(super) fn restore(&mut self) -> Result<(), WorkspaceError> {
        let Some(snapshot) = self.state_repository.load()? else {
            return Ok(());
        };
        self.restore_snapshot(snapshot)
    }

    fn recover_document_draft(&self, draft: &str) -> Result<DocumentCache, WorkspaceError> {
        let cache = self
            .document_connection
            .create(self.workspace_root())
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        self.document_connection
            .edit(
                &cache.id,
                cache.document.revision(),
                0..cache.document.len_chars(),
                draft,
            )
            .map_err(|error| WorkspaceError::new(error.to_string()))
    }

    pub fn recover_draft(&mut self, draft: &str) -> Result<(), DocumentError> {
        let cache = self
            .recover_document_draft(draft)
            .map_err(|error| DocumentError::io(error.to_string()))?;
        let id = cache.id.clone();
        self.documents.push(OpenDocument::from_cache(
            cache,
            DocumentViewState {
                document_id: Some(id),
                ..Default::default()
            },
        ));
        self.active = Some(self.documents.len() - 1);
        // 文書復旧は成功している。表示状態の保存失敗は警告として保持する。
        self.persist_best_effort();
        Ok(())
    }

    pub fn restore_snapshot(&mut self, snapshot: WorkspaceViewState) -> Result<(), WorkspaceError> {
        self.workspace_restore_root = snapshot.root.clone();
        self.detach_documents();
        self.documents.clear();
        self.active = None;
        self.workspace_root = None;
        self.workspace_id = None;
        self.file_tree.clear();
        self.workspace_name = "No Workspace".to_owned();
        if let Some(root) = snapshot.root {
            let workspace = self
                .document_connection
                .workspace(&root)
                .map_err(|error| WorkspaceError::new(error.to_string()))
                .and_then(|id| {
                    let identity = self.repository.identity(&root);
                    self.repository
                        .list_tree(&root)
                        .map(|tree| (id, tree, identity))
                });
            match workspace {
                Ok((id, tree, identity)) => {
                    self.workspace_id = Some(id);
                    self.workspace_name =
                        workspace_display_name(identity, &root).unwrap_or_default();
                    self.file_tree = tree;
                    self.workspace_root = Some(root);
                }
                Err(error) => {
                    self.restore_warning =
                        Some(format!("Workspace を復元できませんでした: {error}"));
                }
            }
        }
        let mut restored_active = None;
        for view in snapshot.open_documents {
            let was_active = snapshot.active_document_id.is_some()
                && view.document_id == snapshot.active_document_id;
            let attached = view
                .document_id
                .as_ref()
                .and_then(|id| self.document_connection.attach(id).ok());
            let recovered = attached.is_some();
            let cache = attached.map(Ok).unwrap_or_else(|| {
                if view.path.as_os_str().is_empty() {
                    self.document_connection.create(self.workspace_root())
                } else {
                    self.document_connection.open(&view.path)
                }
            });
            let mut cache = match cache {
                Ok(cache) => cache,
                Err(error) => {
                    let Some(draft) = &view.draft_content else {
                        continue;
                    };
                    let cache = self.recover_document_draft(draft)?;
                    self.restore_warning = Some(format!(
                        "元の文書を開けないため復元 draft を未保存文書として開きました: {error}"
                    ));
                    cache
                }
            };
            if let Some(draft) = &view.draft_content
                && cache.document.content_for_save() != *draft
            {
                if recovered || cache.reused {
                    if recovered && was_active {
                        restored_active = Some(self.documents.len());
                    }
                    self.documents
                        .push(OpenDocument::from_cache(cache, view.clone()));
                    cache = self
                        .document_connection
                        .create(self.workspace_root())
                        .map_err(|error| WorkspaceError::new(error.to_string()))?;
                    self.restore_warning = Some(
                        "復元 draft は共有文書を上書きせず未保存文書として開きました".to_owned(),
                    );
                }
                match self.document_connection.edit(
                    &cache.id,
                    cache.document.revision(),
                    0..cache.document.len_chars(),
                    draft,
                ) {
                    Ok(updated) => cache = updated,
                    Err(error) => {
                        let current = self.document_connection.attach(&cache.id).ok();
                        cache = self.recover_document_draft(draft)?;
                        if let Some(current) = current {
                            self.documents
                                .push(OpenDocument::from_cache(current, view.clone()));
                        }
                        self.restore_warning = Some(format!(
                            "復元 draft の適用に失敗したため未保存文書として開きました: {error}"
                        ));
                    }
                }
            }
            let id = cache.id.clone();
            if was_active && restored_active.is_none() {
                restored_active = Some(self.documents.len());
            }
            self.documents.push(OpenDocument::from_cache(
                cache,
                DocumentViewState {
                    document_id: Some(id),
                    ..view
                },
            ));
        }
        self.active = restored_active.or_else(|| {
            snapshot.active_path.and_then(|path| {
                self.documents
                    .iter()
                    .position(|open| open.document.path() == Some(path.as_path()))
            })
        });
        if self.active.is_none() && !self.documents.is_empty() {
            self.active = Some(0);
        }
        Ok(())
    }

    pub(super) fn persist_best_effort(&mut self) {
        if let Err(error) = self.persist() {
            self.restore_warning = Some(error.to_string());
        }
    }

    pub(super) fn detach_documents(&mut self) {
        for open in &self.documents {
            if let Err(error) = self.document_connection.close(&open.id) {
                self.restore_warning = Some(error.to_string());
            }
        }
    }

    pub(crate) fn persist(&self) -> Result<(), WorkspaceError> {
        self.state_repository.save(&self.snapshot())
    }
}
