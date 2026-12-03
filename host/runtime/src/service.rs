use std::{
    collections::HashMap,
    error::Error,
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64},
        mpsc,
    },
    thread,
    time::Duration,
};

use protocol_wire::{EventEnvelope, RequestEnvelope, ResponseEnvelope, SessionId, WorkspaceId};

use crate::{
    BackendEventReceiver, BackendEventSink, BackendSession, BackendStateError,
    WorkspaceRegistration,
};

/// Document の所有権解放と外部変更を回収する間隔。
const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(25);
const SUBSCRIBER_QUEUE_CAPACITY: usize = 256;

#[derive(Clone)]
pub struct BackendService {
    inner: Arc<ServiceInner>,
}

struct ServiceInner {
    sender: Mutex<Option<mpsc::SyncSender<Command>>>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
    workbenches: Mutex<HashMap<WorkspaceId, Arc<PersistedWorkbench>>>,
    /// Worker の外で実行中の検索。Session の切断でキャンセルする。
    searches: Mutex<HashMap<u64, ActiveSearch>>,
    next_search: AtomicU64,
}

struct ActiveSearch {
    session_id: SessionId,
    cancelled: Arc<AtomicBool>,
}

struct PersistedWorkbench {
    store: Arc<dyn crate::WorkbenchPersistence>,
    gate: Mutex<()>,
}

impl ServiceInner {
    fn sender(&self) -> Result<mpsc::SyncSender<Command>, BackendServiceError> {
        self.sender
            .lock()
            .map_err(|_| BackendServiceError::Unavailable)?
            .clone()
            .ok_or(BackendServiceError::Unavailable)
    }
}

impl Drop for ServiceInner {
    fn drop(&mut self) {
        if let Ok(sender) = self.sender.get_mut()
            && let Some(sender) = sender.take()
        {
            let _ = sender.send(Command::Shutdown);
            drop(sender);
        }
        if let Ok(thread) = self.thread.get_mut()
            && let Some(thread) = thread.take()
        {
            let _ = thread.join();
        }
    }
}

enum Command {
    CommitWorkbench {
        workspace_id: WorkspaceId,
        expected: u64,
        saved: protocol_types::workbench::VersionedViewState,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    ReserveWorktreeRemoval {
        root: std::path::PathBuf,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    ReleaseWorktreeRemoval {
        root: std::path::PathBuf,
        respond: mpsc::SyncSender<()>,
    },
    PrepareWorkspaceOperation {
        session: BackendSession,
        request: protocol_wire::WorkspaceOperationRequest,
        respond:
            mpsc::SyncSender<Result<crate::state::PreparedWorkspaceOperation, BackendStateError>>,
    },
    CompleteWorkspaceOperation {
        workspace_id: WorkspaceId,
        changed: bool,
        request_id: protocol_wire::RequestId,
        result: Result<protocol_wire::WorkspaceOperationResponse, BackendStateError>,
        admitted: bool,
        respond: mpsc::SyncSender<ResponseEnvelope>,
    },
    RelocateDocument {
        source: WorkspaceId,
        destination: WorkspaceId,
        document_id: protocol_wire::DocumentId,
        revision: protocol_wire::Revision,
        path: protocol_wire::WorkspaceRelativePath,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    RegisterWorkspace {
        registration: WorkspaceRegistration,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    PrepareWorkspaceSearch {
        session: BackendSession,
        request: protocol_wire::WorkspaceSearchRequest,
        respond: mpsc::SyncSender<Result<crate::state::PreparedWorkspaceSearch, BackendStateError>>,
    },
    Dispatch {
        session: BackendSession,
        request: RequestEnvelope,
        respond: mpsc::SyncSender<ResponseEnvelope>,
    },
    DispatchWithSubscription {
        session: BackendSession,
        request: RequestEnvelope,
        sink: Arc<dyn BackendEventSink>,
        respond: mpsc::SyncSender<ResponseEnvelope>,
    },
    Subscribe {
        session: BackendSession,
        respond: mpsc::SyncSender<Result<BackendEventReceiver, BackendStateError>>,
    },
    PublishExtensionEvent {
        workspace_id: WorkspaceId,
        extension_id: String,
        topic: String,
        payload: protocol_wire::ExtensionEventPayload,
        respond: mpsc::SyncSender<Result<protocol_wire::EventSequence, BackendStateError>>,
    },
    ExtensionWatchSubscribe {
        extension_id: String,
        workspace_id: WorkspaceId,
        respond: mpsc::SyncSender<Result<BackendEventReceiver, BackendStateError>>,
    },
    ExtensionWatchUnsubscribe {
        extension_id: String,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    Disconnect(SessionId),
    Shutdown,
}

struct Subscriber {
    workspace_id: WorkspaceId,
    sink: Arc<dyn BackendEventSink>,
}

struct ChannelEventSink {
    sender: mpsc::SyncSender<EventEnvelope>,
}

impl BackendEventSink for ChannelEventSink {
    fn try_send(&self, event: EventEnvelope) -> bool {
        self.sender.try_send(event).is_ok()
    }
}

mod frontend;
mod worker;
#[cfg(test)]
use worker::is_watch_event;

#[cfg(test)]
mod tests {
    use super::is_watch_event;
    use protocol_wire::{DocumentId, EventBody, Revision, WorkspaceId};

    #[test]
    fn watch_events_are_the_existing_workspace_notification_kinds() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        assert!(is_watch_event(&EventBody::WorkspaceChanged {
            workspace_id: workspace_id.clone()
        }));
        assert!(is_watch_event(&EventBody::FilesChanged {
            workspace_id: workspace_id.clone()
        }));
        assert!(is_watch_event(&EventBody::DocumentSaved {
            document_id: DocumentId::try_new("document-1").unwrap(),
            revision: Revision::new(1),
        }));
        assert!(!is_watch_event(&EventBody::WorkbenchChanged {
            workspace_id,
            revision: 1,
        }));
        assert!(!is_watch_event(&EventBody::ExtensionEvent {
            workspace_id: protocol_wire::WorkspaceId::try_new("workspace-1").unwrap(),
            extension_id: "dev.example.git".into(),
            topic: "status.changed".into(),
            payload: protocol_wire::ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
        }));
    }
}

#[derive(Debug)]
pub enum BackendServiceError {
    ThreadSpawn(std::io::Error),
    State(BackendStateError),
    Rejected(protocol_wire::ProtocolError),
    Connection(String),
    Unavailable,
}

impl fmt::Display for BackendServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ThreadSpawn(error) => {
                write!(formatter, "failed to start backend worker: {error}")
            }
            Self::State(error) => write!(formatter, "backend state rejected operation: {error}"),
            Self::Rejected(error) => {
                write!(
                    formatter,
                    "backend rejected request: {}",
                    error.detail.as_deref().unwrap_or(error.code.as_str())
                )
            }
            Self::Unavailable => formatter.write_str("backend worker is unavailable"),
            Self::Connection(detail) => write!(formatter, "Host接続: {detail}"),
        }
    }
}

impl Error for BackendServiceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::ThreadSpawn(error) => Some(error),
            Self::State(error) => Some(error),
            Self::Unavailable | Self::Rejected(_) | Self::Connection(_) => None,
        }
    }
}
