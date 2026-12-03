use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use protocol_types::document::{DocumentError, DocumentRepository, FileData, FileFingerprint};
use protocol_types::editor_core::{ConversationId, WorkspaceId};
use protocol_types::settings::{SettingsError, SettingsRepository};
use protocol_types::workspace::{FileEntry, FileEntryKind, WorkspaceError, WorkspaceIdentity};

use crate::*;

use super::document_support::MemoryDocuments;

#[derive(Default)]
pub(crate) struct MemoryRepository(pub(crate) Mutex<HashMap<PathBuf, FileData>>);

pub(crate) struct FailingSettingsRepository(
    pub(crate) Mutex<protocol_types::settings::SettingsDocument>,
);

impl SettingsRepository for FailingSettingsRepository {
    fn load(&self) -> Result<protocol_types::settings::SettingsDocument, SettingsError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(&self, _: &protocol_types::settings::SettingsDocument) -> Result<(), SettingsError> {
        Err(SettingsError::new("settings storage unavailable"))
    }
}

impl DocumentRepository for MemoryRepository {
    fn read_file(&self, path: &Path) -> Result<FileData, DocumentError> {
        self.0
            .lock()
            .unwrap()
            .get(path)
            .cloned()
            .ok_or_else(|| DocumentError::io("not found"))
    }

    fn write_file(
        &self,
        path: &Path,
        content: &[u8],
        expected: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        let mut files = self.0.lock().unwrap();
        if let Some(current) = files.get(path)
            && Some(&current.fingerprint) != expected
        {
            return Err(DocumentError::conflict("changed"));
        }
        let fingerprint = test_fingerprint(content);
        files.insert(
            path.to_owned(),
            FileData {
                bytes: content.to_vec(),
                fingerprint: fingerprint.clone(),
            },
        );
        Ok(fingerprint)
    }

    fn fingerprint(&self, path: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(path)
            .map(|data| data.fingerprint.clone()))
    }
}

impl WorkspaceRepository for MemoryRepository {
    fn create_directory(&self, _: &Path, _: &str) -> Result<(), WorkspaceError> {
        Err(WorkspaceError::new("Unsupported"))
    }
    fn list_tree(&self, root: &Path) -> Result<Vec<FileEntry>, WorkspaceError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .keys()
            .map(|path| FileEntry {
                path: path.clone(),
                relative_path: path.strip_prefix(root).unwrap_or(path).to_owned(),
                kind: FileEntryKind::File,
                depth: 0,
            })
            .collect())
    }
}

#[derive(Default)]
pub(crate) struct MemoryState {
    pub(crate) snapshot: Mutex<Option<WorkspaceViewState>>,
    pub(crate) saves: std::sync::atomic::AtomicUsize,
    pub(crate) fail: std::sync::atomic::AtomicBool,
}

impl WorkspaceStateRepository for MemoryState {
    fn load(&self) -> Result<Option<WorkspaceViewState>, WorkspaceError> {
        Ok(self.snapshot.lock().unwrap().clone())
    }

    fn save(&self, snapshot: &WorkspaceViewState) -> Result<(), WorkspaceError> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(WorkspaceError::new("disk full"));
        }
        self.saves
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *self.snapshot.lock().unwrap() = Some(snapshot.clone());
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct MemoryConversationState(pub(crate) Mutex<ConversationState>);

impl ConversationRepository for MemoryConversationState {
    fn load(&self) -> Result<ConversationState, WorkspaceError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn save(
        &self,
        _expected: &ConversationState,
        projects: &[Project],
        records: &[ConversationRecord],
        active: &ConversationId,
    ) -> Result<(), WorkspaceError> {
        *self.0.lock().unwrap() = (projects.to_vec(), records.to_vec(), Some(active.clone()));
        Ok(())
    }
}

/// set_workspace の委譲を記録する Repository。
#[derive(Default)]
pub(crate) struct WorkspaceRecordingConversationState {
    pub(crate) state: Mutex<ConversationState>,
    pub(crate) workspaces: Mutex<Vec<Option<WorkspaceId>>>,
}

impl ConversationRepository for WorkspaceRecordingConversationState {
    fn load(&self) -> Result<ConversationState, WorkspaceError> {
        Ok(self.state.lock().unwrap().clone())
    }

    fn save(
        &self,
        _expected: &ConversationState,
        projects: &[Project],
        records: &[ConversationRecord],
        active: &ConversationId,
    ) -> Result<(), WorkspaceError> {
        *self.state.lock().unwrap() = (projects.to_vec(), records.to_vec(), Some(active.clone()));
        Ok(())
    }

    fn set_workspace(&self, workspace: Option<&WorkspaceId>) {
        self.workspaces.lock().unwrap().push(workspace.cloned());
    }
}

pub(crate) struct FixedDialog {
    pub(crate) workspace: Option<PathBuf>,
    pub(crate) save: Option<PathBuf>,
}

impl WorkspaceDialog for FixedDialog {
    fn choose_workspace_path(&self) -> Option<PathBuf> {
        self.workspace.clone()
    }

    fn choose_save_path(&self, _suggested_name: &str) -> Option<PathBuf> {
        self.save.clone()
    }
}

pub(crate) fn test_fingerprint(bytes: &[u8]) -> FileFingerprint {
    FileFingerprint::new(
        bytes.len() as u64,
        Some(bytes.len() as u128),
        bytes.len() as u64,
    )
}

pub(crate) fn insert_file(repository: &MemoryRepository, path: PathBuf, content: &str) {
    repository.0.lock().unwrap().insert(
        path,
        FileData {
            bytes: content.as_bytes().to_vec(),
            fingerprint: test_fingerprint(content.as_bytes()),
        },
    );
}

pub(crate) fn session(repository: Arc<MemoryRepository>, state: Arc<MemoryState>) -> EditorSession {
    let documents = Arc::new(MemoryDocuments::new(repository.clone()));
    EditorSession::new(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        state,
        documents,
    )
}

/// Web / Remote の接続経路を模す。表示名は Host の connect 応答だけで決まり、
/// 切替候補の一覧を持たない。
#[derive(Default)]
pub(crate) struct IdentityRepository {
    identity: Mutex<Option<WorkspaceIdentity>>,
    unavailable: std::sync::atomic::AtomicBool,
}

impl IdentityRepository {
    pub(crate) fn with_identity(identity: WorkspaceIdentity) -> Self {
        Self {
            identity: Mutex::new(Some(identity)),
            unavailable: std::sync::atomic::AtomicBool::new(false),
        }
    }

    pub(crate) fn fail(&self, fail: bool) {
        self.unavailable
            .store(fail, std::sync::atomic::Ordering::SeqCst);
    }
}

impl WorkspaceRepository for IdentityRepository {
    fn create_directory(&self, _: &Path, _: &str) -> Result<(), WorkspaceError> {
        Err(WorkspaceError::new("Unsupported"))
    }

    fn list_tree(&self, _: &Path) -> Result<Vec<FileEntry>, WorkspaceError> {
        Ok(Vec::new())
    }

    fn identity(&self, _: &Path) -> Result<Option<WorkspaceIdentity>, WorkspaceError> {
        if self.unavailable.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(WorkspaceError::new("workspace.connect failed"));
        }
        Ok(self.identity.lock().unwrap().clone())
    }
}

pub(crate) fn identity_session(repository: Arc<IdentityRepository>) -> EditorSession {
    EditorSession::new(
        repository,
        Arc::new(FixedDialog {
            workspace: None,
            save: None,
        }),
        Arc::new(MemoryState::default()),
        Arc::new(MemoryDocuments::new(Arc::new(MemoryRepository::default()))),
    )
}

pub(crate) fn repo_identity(name: &str, root_name: &str) -> WorkspaceIdentity {
    WorkspaceIdentity {
        id: WorkspaceId::new("workspace-1"),
        name: name.to_owned(),
        root_name: root_name.to_owned(),
    }
}
