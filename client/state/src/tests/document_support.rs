use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use protocol_types::document::{
    Document, DocumentCache, DocumentConnection, DocumentError, DocumentRepository, Revision,
};
use protocol_types::editor_core::{DocumentId, WorkspaceId};

use super::support::MemoryRepository;

pub(crate) struct MemoryDocuments {
    repository: Arc<MemoryRepository>,
    pub(crate) documents: Arc<Mutex<HashMap<DocumentId, Document>>>,
    pub(crate) concurrent_edit: Arc<Mutex<Option<String>>>,
    pub(crate) workspace_failure: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) faults: Arc<Mutex<CloseFaults>>,
    session: protocol_types::editor_core::SessionId,
    pub(crate) owner: Arc<Mutex<Option<protocol_types::editor_core::SessionId>>>,
}

#[derive(Default)]
pub(crate) struct CloseFaults {
    pub(crate) fail_close: Option<(DocumentId, bool)>,
    pub(crate) fail_attach: bool,
    pub(crate) fail_discard_response: bool,
    pub(crate) fail_save: bool,
    pub(crate) attached: std::collections::HashSet<DocumentId>,
    pub(crate) closed: Vec<DocumentId>,
    pub(crate) discarded: Vec<DocumentId>,
}

impl MemoryDocuments {
    pub(crate) fn new(repository: Arc<MemoryRepository>) -> Self {
        Self {
            repository,
            documents: Arc::new(Mutex::new(HashMap::new())),
            concurrent_edit: Arc::new(Mutex::new(None)),
            workspace_failure: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            faults: Arc::new(Mutex::new(CloseFaults::default())),
            session: protocol_types::editor_core::SessionId::new("test-session"),
            owner: Arc::new(Mutex::new(None)),
        }
    }

    fn cache(&self, id: &DocumentId, document: &Document) -> DocumentCache {
        let actual = document
            .path()
            .and_then(|path| self.repository.fingerprint(path).ok().flatten());
        let owner = self.owner.lock().unwrap().clone();
        DocumentCache {
            reused: true,
            id: id.clone(),
            document: document.clone(),
            can_undo: document.can_undo(),
            can_redo: document.can_redo(),
            external_change: document.external_change(actual.as_ref()),
            is_owner: owner.as_ref() == Some(&self.session),
            owner,
        }
    }

    fn mutate(
        &self,
        id: &DocumentId,
        revision: Revision,
        operation: impl FnOnce(&mut Document) -> Result<(), DocumentError>,
    ) -> Result<DocumentCache, DocumentError> {
        let mut documents = self.documents.lock().unwrap();
        let document = documents
            .get_mut(id)
            .ok_or_else(|| DocumentError::io("not found"))?;
        if document.revision() != revision {
            return Err(DocumentError::conflict("stale revision"));
        }
        operation(document)?;
        Ok(self.cache(id, document))
    }
}

impl DocumentConnection for MemoryDocuments {
    fn fork(&self) -> Arc<dyn DocumentConnection> {
        Arc::new(Self {
            repository: self.repository.clone(),
            documents: self.documents.clone(),
            concurrent_edit: self.concurrent_edit.clone(),
            workspace_failure: self.workspace_failure.clone(),
            faults: self.faults.clone(),
            session: self.session.clone(),
            owner: self.owner.clone(),
        })
    }
    fn workspace(&self, _: &Path) -> Result<WorkspaceId, DocumentError> {
        if self
            .workspace_failure
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Err(DocumentError::io("workspace temporarily unavailable"));
        }
        Ok(WorkspaceId::new("test-workspace"))
    }
    fn create(&self, _: Option<&Path>) -> Result<DocumentCache, DocumentError> {
        let mut documents = self.documents.lock().unwrap();
        let id = DocumentId::new(format!("test-document-{}", documents.len() + 1));
        let document = Document::new();
        let mut cache = self.cache(&id, &document);
        cache.reused = false;
        documents.insert(id, document);
        Ok(cache)
    }
    fn open(&self, path: &Path) -> Result<DocumentCache, DocumentError> {
        let mut documents = self.documents.lock().unwrap();
        if let Some((id, document)) = documents
            .iter()
            .find(|(_, document)| document.path() == Some(path))
        {
            return Ok(self.cache(id, document));
        }
        let document = Document::from_file(path.to_owned(), self.repository.read_file(path)?)?;
        let id = DocumentId::new(format!("test-document-{}", documents.len() + 1));
        let mut cache = self.cache(&id, &document);
        cache.reused = false;
        documents.insert(id, document);
        Ok(cache)
    }
    fn attach(&self, id: &DocumentId) -> Result<DocumentCache, DocumentError> {
        let mut faults = self.faults.lock().unwrap();
        if faults.fail_attach {
            return Err(DocumentError::io("attach unavailable"));
        }
        faults.attached.insert(id.clone());
        drop(faults);
        let documents = self.documents.lock().unwrap();
        Ok(self.cache(
            id,
            documents
                .get(id)
                .ok_or_else(|| DocumentError::io("not found"))?,
        ))
    }
    fn claim(&self, id: &DocumentId) -> Result<DocumentCache, DocumentError> {
        *self.owner.lock().unwrap() = Some(self.session.clone());
        self.attach(id)
    }
    fn release(&self, id: &DocumentId) -> Result<DocumentCache, DocumentError> {
        {
            let mut owner = self.owner.lock().unwrap();
            if owner.as_ref().is_some_and(|owner| owner != &self.session) {
                return Err(DocumentError::conflict("owned by another session"));
            }
            *owner = None;
        }
        self.attach(id)
    }
    fn edit(
        &self,
        id: &DocumentId,
        revision: Revision,
        range: Range<usize>,
        replacement: &str,
    ) -> Result<DocumentCache, DocumentError> {
        if let Some(content) = self.concurrent_edit.lock().unwrap().take() {
            self.mutate(id, revision, |document| {
                document
                    .replace_char_range(0..document.len_chars(), &content)
                    .map(|_| ())
            })?;
        }
        self.mutate(id, revision, |document| {
            document.replace_char_range(range, replacement).map(|_| ())
        })
    }
    fn history(
        &self,
        id: &DocumentId,
        revision: Revision,
        undo: bool,
    ) -> Result<DocumentCache, DocumentError> {
        self.mutate(id, revision, |document| {
            if undo {
                document.undo();
            } else {
                document.redo();
            }
            Ok(())
        })
    }
    fn save(
        &self,
        id: &DocumentId,
        revision: Revision,
        path: Option<PathBuf>,
    ) -> Result<DocumentCache, DocumentError> {
        if self.faults.lock().unwrap().fail_save {
            return Err(DocumentError::io("save disk full"));
        }
        self.mutate(id, revision, |document| {
            let path = path
                .or_else(|| document.path().map(Path::to_owned))
                .ok_or_else(|| DocumentError::io("no path"))?;
            let fingerprint = self.repository.write_file(
                &path,
                &document.encoded_bytes(),
                document.saved_fingerprint(),
            )?;
            document.mark_saved(path, fingerprint);
            Ok(())
        })
    }
    fn reload(&self, id: &DocumentId, revision: Revision) -> Result<DocumentCache, DocumentError> {
        self.mutate(id, revision, |document| {
            if document.is_dirty() {
                return Err(DocumentError::conflict("dirty"));
            }
            document.reload(
                self.repository.read_file(
                    document
                        .path()
                        .ok_or_else(|| DocumentError::io("no path"))?,
                )?,
            )
        })
    }
    fn discard(&self, id: &DocumentId, revision: Revision) -> Result<DocumentCache, DocumentError> {
        let result = self.mutate(id, revision, |document| {
            let saved = if document.saved_fingerprint().is_some() {
                let path = document
                    .path()
                    .ok_or_else(|| DocumentError::conflict("no saved path"))?;
                Some(
                    self.repository
                        .read_file(path)
                        .map_err(|_| DocumentError::conflict("saved file unavailable"))?,
                )
            } else {
                None
            };
            document.discard(saved)
        })?;
        let mut faults = self.faults.lock().unwrap();
        faults.discarded.push(id.clone());
        if faults.fail_discard_response {
            faults.fail_discard_response = false;
            return Err(DocumentError::io("discard response lost"));
        }
        Ok(result)
    }

    fn close(&self, id: &DocumentId) -> Result<(), DocumentError> {
        let mut faults = self.faults.lock().unwrap();
        let failure = faults
            .fail_close
            .as_ref()
            .filter(|(target, _)| target == id)
            .cloned();
        if failure.as_ref().is_some_and(|(_, after)| !after) {
            return Err(DocumentError::io("close rejected"));
        }
        faults.attached.remove(id);
        faults.closed.push(id.clone());
        if failure.is_some() {
            faults.fail_close = None;
            return Err(DocumentError::io("close response lost"));
        }
        Ok(())
    }
}
