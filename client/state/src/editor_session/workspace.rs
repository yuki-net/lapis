use super::*;
use std::path::PathBuf;
use std::sync::Arc;

use protocol_types::document::{DocumentCache, DocumentConnection, DocumentError};
use protocol_types::workspace::WorkspaceError;

impl EditorSession {
    pub fn choose_workspace(&mut self) -> Result<DocumentAction, WorkspaceError> {
        let Some(root) = self.file_dialog.choose_workspace_path() else {
            return Ok(DocumentAction::Cancelled);
        };
        self.open_workspace(root)?;
        Ok(DocumentAction::Completed)
    }

    pub fn choose_file(&mut self) -> Result<DocumentAction, DocumentError> {
        let Some(path) = self.file_dialog.choose_file_path() else {
            return Ok(DocumentAction::Cancelled);
        };
        self.open_path(path)?;
        Ok(DocumentAction::Completed)
    }

    pub fn open_workspace(&mut self, root: PathBuf) -> Result<(), WorkspaceError> {
        let workspace_id = self
            .document_connection
            .workspace(&root)
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        let tree = self.repository.list_tree(&root)?;
        let identity = self.repository.identity(&root);
        self.detach_documents();
        if self.workspace_root.as_deref() != Some(root.as_path()) {
            // 別の Workspace へ移るときは前の名前を引き継がない。
            self.workspace_name.clear();
        }
        if let Some(name) = workspace_display_name(identity, &root) {
            self.workspace_name = name;
        }
        self.workspace_root = Some(root);
        self.workspace_restore_root = None;
        self.workspace_id = Some(workspace_id);
        self.file_tree = tree;
        self.documents.clear();
        self.active = None;
        self.persist()?;
        Ok(())
    }

    pub fn close_workspace(&mut self) -> Result<(), WorkspaceError> {
        self.detach_documents();
        self.workspace_root = None;
        self.workspace_restore_root = None;
        self.workspace_id = None;
        self.workspace_name = "No Workspace".to_owned();
        self.file_tree.clear();
        self.documents.clear();
        self.active = None;
        self.persist()?;
        Ok(())
    }

    pub fn repository(&self) -> Arc<dyn WorkspaceRepository> {
        self.repository.clone()
    }

    /// 残すattachmentを再確立する。一部の取得失敗でも他のcache更新は保持する。
    pub fn refresh_documents(&mut self) -> Result<(), DocumentError> {
        let mut failure = None;
        for open in &mut self.documents {
            match self.document_connection.attach(&open.id) {
                Ok(cache) => open.update(cache),
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// I/Oを行わず、Clientが最後に確認したattachmentと文書cacheを返す。
    pub fn document_caches(&self) -> Vec<DocumentCache> {
        self.documents
            .iter()
            .map(|open| DocumentCache {
                id: open.id.clone(),
                document: open.document.clone(),
                can_undo: open.can_undo,
                can_redo: open.can_redo,
                external_change: open.external_change,
                reused: true,
                owner: open.owner.clone(),
                is_owner: open.is_owner,
            })
            .collect()
    }

    /// 復旧情報の保存完了を終了barrierとして確認する。
    pub fn persist_documents(&self) -> Result<(), WorkspaceError> {
        self.persist()
    }

    pub fn document_connection(&self) -> Arc<dyn DocumentConnection> {
        self.document_connection.clone()
    }

    pub fn file_dialog(&self) -> Arc<dyn WorkspaceDialog> {
        self.file_dialog.clone()
    }

    pub fn state_repository(&self) -> Arc<dyn WorkspaceStateRepository> {
        self.state_repository.clone()
    }

    pub fn new_folder(&mut self) -> Result<(), WorkspaceError> {
        let root = self
            .workspace_root()
            .ok_or_else(|| WorkspaceError::new("Workspace を開いてください"))?;
        let timestamp = unix_time_ms();
        self.repository
            .create_directory(root, &format!("new-folder-{timestamp}"))?;
        self.refresh_file_tree()
    }

    pub fn refresh_file_tree(&mut self) -> Result<(), WorkspaceError> {
        let Some(root) = self.workspace_root.as_deref() else {
            return Ok(());
        };
        self.file_tree = self.repository.list_tree(root)?;
        Ok(())
    }
}
