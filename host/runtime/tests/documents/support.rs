pub(super) use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::Path,
    sync::Arc,
    time::Duration,
};

pub(super) use host_runtime::{
    BackendService, BackendSession, BackendState, FileMetadata, WorkspaceEntry, WorkspaceEntryKind,
    WorkspaceFileBackend, WorkspaceRegistration,
};
pub(super) use protocol_types::document::{
    DocumentError, DocumentRepository, FileData, FileFingerprint,
};
pub(super) use protocol_wire::{
    DocumentClaimRequest, DocumentCloseRequest, DocumentCreateRequest, DocumentEditRequest,
    DocumentEncoding, DocumentExternalChange, DocumentHistoryRequest, DocumentOpenRequest,
    DocumentSaveRequest, DocumentTextEdit, DocumentTransaction, EventBody, FileTreeRequest,
    REVISION_CONFLICT, RequestBody, RequestEnvelope, RequestId, ResponseBody, Revision, SessionId,
    SnapshotReason, SnapshotRequest, WorkspaceCloseRequest, WorkspaceConnectRequest, WorkspaceId,
    WorkspaceRelativePath,
};

#[derive(Default)]
pub(super) struct TestFiles;

impl DocumentRepository for TestFiles {
    fn read_file(&self, path: &Path) -> Result<FileData, DocumentError> {
        let bytes = fs::read(path).map_err(|error| DocumentError::io(error.to_string()))?;
        Ok(FileData {
            fingerprint: fingerprint(path, &bytes)?,
            bytes,
        })
    }

    fn write_file(
        &self,
        path: &Path,
        content: &[u8],
        expected: Option<&FileFingerprint>,
    ) -> Result<FileFingerprint, DocumentError> {
        let actual = self.fingerprint(path)?;
        if expected != actual.as_ref() {
            return Err(DocumentError::conflict("external file change"));
        }
        fs::write(path, content).map_err(|error| DocumentError::io(error.to_string()))?;
        fingerprint(path, content)
    }

    fn fingerprint(&self, path: &Path) -> Result<Option<FileFingerprint>, DocumentError> {
        match fs::read(path) {
            Ok(bytes) => fingerprint(path, &bytes).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(DocumentError::io(error.to_string())),
        }
    }
}

impl WorkspaceFileBackend for TestFiles {
    fn create_directory(
        &self,
        _: &std::path::Path,
    ) -> Result<(), protocol_types::document::DocumentError> {
        Err(protocol_types::document::DocumentError::io("Unsupported"))
    }
    fn list_children(&self, directory: &Path) -> Result<Vec<WorkspaceEntry>, DocumentError> {
        let mut entries = fs::read_dir(directory)
            .map_err(|error| DocumentError::io(error.to_string()))?
            .map(|entry| {
                let entry = entry.map_err(|error| DocumentError::io(error.to_string()))?;
                let metadata = fs::symlink_metadata(entry.path())
                    .map_err(|error| DocumentError::io(error.to_string()))?;
                let name = entry
                    .file_name()
                    .into_string()
                    .map_err(|_| DocumentError::io("non-UTF-8 file name"))?;
                let kind = if metadata.file_type().is_symlink() {
                    WorkspaceEntryKind::Symlink
                } else if metadata.is_dir() {
                    WorkspaceEntryKind::Directory
                } else {
                    WorkspaceEntryKind::File
                };
                Ok(WorkspaceEntry { name, kind })
            })
            .collect::<Result<Vec<_>, DocumentError>>()?;
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(entries)
    }

    fn metadata(&self, path: &Path) -> Result<Option<FileMetadata>, DocumentError> {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_file() => Ok(Some(FileMetadata {
                byte_len: metadata.len(),
                modified_nanos: metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|duration| duration.as_nanos()),
            })),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(DocumentError::io(error.to_string())),
        }
    }
}

pub(super) fn service(
    root: &Path,
    workspace: &str,
    session: &str,
) -> (BackendService, BackendSession, WorkspaceId) {
    service_with_timeout(root, workspace, session, None)
}

pub(super) fn service_with_timeout(
    root: &Path,
    workspace: &str,
    session: &str,
    document_owner_idle_timeout: Option<Duration>,
) -> (BackendService, BackendSession, WorkspaceId) {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<BackendService>();

    let workspace_id = WorkspaceId::try_new(workspace).unwrap();
    let mut registration = WorkspaceRegistration::new(
        workspace_id.clone(),
        "Snowfairy",
        root.to_owned(),
        Arc::new(TestFiles),
    );
    if let Some(timeout) = document_owner_idle_timeout {
        registration = registration.with_document_owner_idle_timeout(timeout);
    }
    let state = BackendState::new([registration]).unwrap();
    let service = BackendService::start(state).unwrap();
    let session = BackendSession::new(SessionId::try_new(session).unwrap(), workspace_id.clone());
    (service, session, workspace_id)
}

pub(super) fn connect(
    service: &BackendService,
    session: &BackendSession,
    workspace_id: WorkspaceId,
    request: u64,
) {
    assert!(matches!(
        dispatch(
            service,
            session,
            request,
            RequestBody::WorkspaceConnect(WorkspaceConnectRequest { workspace_id }),
        ),
        ResponseBody::WorkspaceConnect(_)
    ));
}

pub(super) fn dispatch(
    service: &BackendService,
    session: &BackendSession,
    request: u64,
    body: RequestBody,
) -> ResponseBody {
    service
        .dispatch(
            session.clone(),
            RequestEnvelope {
                request_id: RequestId::try_new(format!("request-{request}")).unwrap(),
                body,
            },
        )
        .unwrap()
        .body
}

fn fingerprint(path: &Path, bytes: &[u8]) -> Result<FileFingerprint, DocumentError> {
    let modified_nanos = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos());
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    Ok(FileFingerprint::new(
        bytes.len() as u64,
        modified_nanos,
        hasher.finish(),
    ))
}
