//! `DocumentClient` のテスト用 fixture。client_adapter のテストと desktop-ui の
//! window_host / editor のテストが共有する。

use super::*;
use desktop_client::{
    ConversationRepository, WorkspaceDialog, WorkspaceRepository, WorkspaceStateRepository,
    WorkspaceViewState,
};
use document::{Document, DocumentConnection, DocumentError, ExternalChange, Revision};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
};
use workspace::WorkspaceError;

#[derive(Default)]
pub struct State {
    pub documents: HashMap<DocumentId, Document>,
    pub attached: HashSet<DocumentId>,
    pub closed: Vec<DocumentId>,
    pub fail_close: Option<DocumentId>,
    pub fail_attach: bool,
    pub fail_attach_after_close: bool,
    pub fail_persist: bool,
    /// ConversationRepository へ委譲された Workspace の記録。
    pub workspace_calls: Vec<Option<WorkspaceId>>,
}

#[derive(Clone, Default)]
pub struct Fixture(pub Arc<Mutex<State>>);
impl Fixture {
    fn cache(id: &DocumentId, document: &Document) -> DocumentCache {
        DocumentCache {
            id: id.clone(),
            document: document.clone(),
            can_undo: document.can_undo(),
            can_redo: document.can_redo(),
            external_change: ExternalChange::Unchanged,
            reused: true,
            owner: None,
            is_owner: false,
        }
    }
    pub fn client(&self) -> DocumentClient {
        let port = Arc::new(self.clone());
        let mut editor =
            EditorSession::new_empty(port.clone(), port.clone(), port.clone(), port.clone());
        for _ in 0..3 {
            editor.new_document();
        }
        let conversation = ConversationSession::new(port.clone(), editor.snapshot());
        DocumentClient::new(
            editor,
            conversation,
            port.clone(),
            #[cfg(not(target_family = "wasm"))]
            None,
        )
    }
    pub fn view() -> PersistedView {
        PersistedView {
            document: None,
            layout: Default::default(),
            execution: None,
            terminals: vec![],
            terminal_owner: None,
            input: None,
        }
    }
}
impl DocumentConnection for Fixture {
    fn fork(&self) -> Arc<dyn DocumentConnection> {
        Arc::new(self.clone())
    }
    fn workspace(&self, _: &Path) -> Result<WorkspaceId, DocumentError> {
        Ok(WorkspaceId::new("workspace"))
    }
    fn create(&self, _: Option<&Path>) -> Result<DocumentCache, DocumentError> {
        let mut state = self.0.lock().unwrap();
        let id = DocumentId::new(format!("doc-{}", state.documents.len()));
        let document = Document::new();
        let cache = Self::cache(&id, &document);
        state.documents.insert(id.clone(), document);
        state.attached.insert(id);
        Ok(cache)
    }
    fn open(&self, _: &Path) -> Result<DocumentCache, DocumentError> {
        unimplemented!()
    }
    fn attach(&self, id: &DocumentId) -> Result<DocumentCache, DocumentError> {
        let mut state = self.0.lock().unwrap();
        if state.fail_attach {
            return Err(DocumentError::io("attachment unavailable"));
        }
        let cache = Self::cache(id, state.documents.get(id).unwrap());
        state.attached.insert(id.clone());
        Ok(cache)
    }
    fn edit(
        &self,
        id: &DocumentId,
        revision: Revision,
        range: std::ops::Range<usize>,
        text: &str,
    ) -> Result<DocumentCache, DocumentError> {
        let mut state = self.0.lock().unwrap();
        let document = state.documents.get_mut(id).unwrap();
        assert_eq!(document.revision(), revision);
        document.replace_char_range(range, text)?;
        Ok(Self::cache(id, document))
    }
    fn history(
        &self,
        _: &DocumentId,
        _: Revision,
        _: bool,
    ) -> Result<DocumentCache, DocumentError> {
        unimplemented!()
    }
    fn save(
        &self,
        _: &DocumentId,
        _: Revision,
        _: Option<PathBuf>,
    ) -> Result<DocumentCache, DocumentError> {
        Err(DocumentError::io("save unavailable"))
    }
    fn reload(&self, _: &DocumentId, _: Revision) -> Result<DocumentCache, DocumentError> {
        unimplemented!()
    }
    fn discard(&self, id: &DocumentId, revision: Revision) -> Result<DocumentCache, DocumentError> {
        let mut state = self.0.lock().unwrap();
        let document = state.documents.get_mut(id).unwrap();
        assert_eq!(document.revision(), revision);
        document.discard(None)?;
        Ok(Self::cache(id, document))
    }
    fn close(&self, id: &DocumentId) -> Result<(), DocumentError> {
        let mut state = self.0.lock().unwrap();
        if state.fail_close.as_ref() == Some(id) {
            return Err(DocumentError::io("close unavailable"));
        }
        state.attached.remove(id);
        state.closed.push(id.clone());
        state.fail_attach |= state.fail_attach_after_close;
        Ok(())
    }
}
impl WorkspaceRepository for Fixture {
    fn create_directory(&self, _: &Path, _: &str) -> Result<(), WorkspaceError> {
        unimplemented!()
    }
    fn list_tree(&self, _: &Path) -> Result<Vec<FileEntry>, WorkspaceError> {
        Ok(vec![])
    }
}
impl WorkspaceDialog for Fixture {
    fn choose_workspace_path(&self) -> Option<PathBuf> {
        None
    }
    fn choose_save_path(&self, _: &str) -> Option<PathBuf> {
        None
    }
}
impl WorkspaceStateRepository for Fixture {
    fn load(&self) -> Result<Option<WorkspaceViewState>, WorkspaceError> {
        Ok(None)
    }
    fn save(&self, _: &WorkspaceViewState) -> Result<(), WorkspaceError> {
        Ok(())
    }
}
impl ConversationRepository for Fixture {
    fn load(&self) -> Result<desktop_client::ConversationState, WorkspaceError> {
        Ok(Default::default())
    }
    fn save(
        &self,
        _: &desktop_client::ConversationState,
        _: &[desktop_client::Project],
        _: &[ConversationRecord],
        _: &ConversationId,
    ) -> Result<(), WorkspaceError> {
        if self.0.lock().unwrap().fail_persist {
            Err(WorkspaceError::new("view disk full"))
        } else {
            Ok(())
        }
    }
    fn set_workspace(&self, workspace: Option<&WorkspaceId>) {
        self.0
            .lock()
            .unwrap()
            .workspace_calls
            .push(workspace.cloned());
    }
}
impl git::GitConnection for Fixture {
    fn status(
        &self,
        _: &WorkspaceId,
        _: Option<&editor_core::TaskId>,
    ) -> Result<git::GitSnapshot, git::GitError> {
        Err(git::GitError::new(git::GitErrorKind::Io, "git unavailable"))
    }

    fn diff(
        &self,
        _: &WorkspaceId,
        _: Option<&editor_core::TaskId>,
        _: &str,
    ) -> Result<git::GitDiffSnapshot, git::GitError> {
        Err(git::GitError::new(git::GitErrorKind::Io, "git unavailable"))
    }

    fn worktrees(&self, _: &WorkspaceId) -> Result<Vec<git::WorktreeSnapshot>, git::GitError> {
        Err(git::GitError::new(git::GitErrorKind::Io, "git unavailable"))
    }

    fn create_worktree(&self, _: &WorkspaceId) -> Result<git::WorktreeSnapshot, git::GitError> {
        Err(git::GitError::new(git::GitErrorKind::Io, "git unavailable"))
    }

    fn import_file(
        &self,
        _: &WorkspaceId,
        _: &editor_core::TaskId,
        _: &str,
    ) -> Result<git::WorktreeSnapshot, git::GitError> {
        Err(git::GitError::new(git::GitErrorKind::Io, "git unavailable"))
    }

    fn discard_worktree(
        &self,
        _: &WorkspaceId,
        _: &editor_core::TaskId,
    ) -> Result<git::WorktreeSnapshot, git::GitError> {
        Err(git::GitError::new(git::GitErrorKind::Io, "git unavailable"))
    }
}

pub fn plan(
    client: &DocumentClient,
) -> Vec<(
    DocumentId,
    desktop_client::DocumentCloseDisposition,
    Revision,
)> {
    client
        .editor
        .document_caches()
        .into_iter()
        .map(|cache| {
            (
                cache.id,
                desktop_client::DocumentCloseDisposition::PreserveChanges,
                cache.document.revision(),
            )
        })
        .collect()
}
