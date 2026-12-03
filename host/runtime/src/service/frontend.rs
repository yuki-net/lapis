use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
};

use protocol_wire::{RequestEnvelope, ResponseBody, ResponseEnvelope, SessionId, WorkspaceId};

use crate::{
    BackendEventReceiver, BackendEventSink, BackendServiceError, BackendSession, BackendState,
    WorkspaceRegistration,
};

use super::worker::run_worker;
use super::{ActiveSearch, BackendService, Command, PersistedWorkbench, ServiceInner};

impl BackendService {
    /// Worktree 削除の予約。Host は削除前に未保存 Document と接続 Session を確認する。
    pub fn reserve_worktree_removal(
        &self,
        root: std::path::PathBuf,
    ) -> Result<(), BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::ReserveWorktreeRemoval { root, respond })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)
    }

    pub fn release_worktree_removal(&self, root: &std::path::Path) {
        let (respond, receive) = mpsc::sync_channel(1);
        if self.inner.sender().is_ok_and(|sender| {
            sender
                .send(Command::ReleaseWorktreeRemoval {
                    root: root.to_owned(),
                    respond,
                })
                .is_ok()
        }) {
            let _ = receive.recv();
        }
    }

    pub fn relocate_document(
        &self,
        source: WorkspaceId,
        destination: WorkspaceId,
        document_id: protocol_wire::DocumentId,
        revision: protocol_wire::Revision,
        path: protocol_wire::WorkspaceRelativePath,
    ) -> Result<(), BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::RelocateDocument {
                source,
                destination,
                document_id,
                revision,
                path,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)
    }
    pub fn start(state: BackendState) -> Result<Self, BackendServiceError> {
        let (sender, receiver) = mpsc::sync_channel(64);
        let thread = thread::Builder::new()
            .name("snowfairy-runtime".to_owned())
            .spawn(move || run_worker(state, receiver))
            .map_err(BackendServiceError::ThreadSpawn)?;
        Ok(Self {
            inner: Arc::new(ServiceInner {
                sender: Mutex::new(Some(sender)),
                thread: Mutex::new(Some(thread)),
                workbenches: Mutex::new(HashMap::new()),
                searches: Mutex::new(HashMap::new()),
                next_search: AtomicU64::new(1),
            }),
        })
    }

    pub fn register_workspace(
        &self,
        mut registration: WorkspaceRegistration,
    ) -> Result<(), BackendServiceError> {
        let workspace_id = registration.workspace_id.clone();
        let persistence = registration.workbench_persistence.take();
        if let Some(store) = &persistence {
            registration.workbench_initial =
                store.load().map_err(|_| BackendServiceError::Unavailable)?;
        }
        // 登録完了前に永続化なしの更新経路へ入らせない。
        let mut workbenches = self
            .inner
            .workbenches
            .lock()
            .map_err(|_| BackendServiceError::Unavailable)?;
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::RegisterWorkspace {
                registration,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)?;
        if let Some(store) = persistence {
            workbenches.insert(
                workspace_id,
                Arc::new(PersistedWorkbench {
                    store,
                    gate: Mutex::new(()),
                }),
            );
        }
        Ok(())
    }

    pub fn dispatch(
        &self,
        session: BackendSession,
        request: RequestEnvelope,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        if let protocol_wire::RequestBody::WorkbenchPut(ref put) = request.body {
            let persistence = self
                .inner
                .workbenches
                .lock()
                .map_err(|_| BackendServiceError::Unavailable)?
                .get(&session.workspace_id)
                .cloned();
            if let Some(persistence) = persistence {
                return self.persist_workbench(session, request.clone(), put.clone(), persistence);
            }
        }
        if let protocol_wire::RequestBody::WorkspaceExecute(operation) = request.body {
            return self.execute_workspace_operation(session, request.request_id, operation);
        }
        if let protocol_wire::RequestBody::WorkspaceSearch(search) = request.body {
            return self.execute_workspace_search(session, request.request_id, search);
        }
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::Dispatch {
                session,
                request,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive.recv().map_err(|_| BackendServiceError::Unavailable)
    }

    fn persist_workbench(
        &self,
        session: BackendSession,
        request: RequestEnvelope,
        put: protocol_wire::WorkbenchPutRequest,
        persistence: Arc<PersistedWorkbench>,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        use protocol_wire::{RequestBody, WorkbenchGetRequest, WorkbenchPutResponse};
        let _guard = persistence
            .gate
            .lock()
            .map_err(|_| BackendServiceError::Unavailable)?;
        let preflight = self.dispatch(
            session,
            RequestEnvelope {
                request_id: request.request_id.clone(),
                body: RequestBody::WorkbenchGet(WorkbenchGetRequest {
                    workspace_id: put.workspace_id.clone(),
                }),
            },
        )?;
        let snapshot = match preflight.body {
            ResponseBody::WorkbenchGet(snapshot) => snapshot,
            body => {
                return Ok(ResponseEnvelope {
                    request_id: request.request_id,
                    body,
                });
            }
        };
        if snapshot.revision != put.expected_revision {
            return Ok(ResponseEnvelope {
                request_id: request.request_id,
                body: ResponseBody::WorkbenchPut(WorkbenchPutResponse::Conflict(snapshot)),
            });
        }
        let current: Option<protocol_types::workbench::ConversationViewState> =
            serde_json::from_value(snapshot.view.clone())
                .map_err(|_| BackendServiceError::Unavailable)?;
        let view = match crate::domain::workbench::parse_update_view(put.view, current.as_ref()) {
            Ok(view) => view,
            Err(error) => {
                return Ok(ResponseEnvelope {
                    request_id: request.request_id,
                    body: ResponseBody::Error(crate::state::protocol_error(error.into())),
                });
            }
        };
        if let Err(error) = crate::domain::workbench::validate_workspace(&view, &put.workspace_id) {
            return Ok(ResponseEnvelope {
                request_id: request.request_id,
                body: ResponseBody::Error(crate::state::protocol_error(error.into())),
            });
        }
        let saved = match persistence
            .store
            .compare_and_save(put.expected_revision, view)
        {
            Ok(crate::WorkbenchStoreResult::Updated(saved)) => saved,
            Ok(crate::WorkbenchStoreResult::Conflict(_)) | Err(_) => {
                return Err(BackendServiceError::Unavailable);
            }
        };
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::CommitWorkbench {
                workspace_id: put.workspace_id,
                expected: put.expected_revision,
                saved: saved.clone(),
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)?;
        let snapshot = crate::domain::workbench::snapshot(&saved)
            .map_err(|error| BackendServiceError::State(error.into()))?;
        Ok(ResponseEnvelope {
            request_id: request.request_id,
            body: ResponseBody::WorkbenchPut(WorkbenchPutResponse::Updated(snapshot)),
        })
    }

    /// 検索は準備（Session と Workspace の検証）だけを worker に任せ、走査は
    /// 呼び出し元 thread で行う。runtime worker は他の要求を処理し続けられる。
    fn execute_workspace_search(
        &self,
        session: BackendSession,
        request_id: protocol_wire::RequestId,
        request: protocol_wire::WorkspaceSearchRequest,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        let search_id = self.inner.next_search.fetch_add(1, Ordering::Relaxed);
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut searches = self
                .inner
                .searches
                .lock()
                .map_err(|_| BackendServiceError::Unavailable)?;
            searches.insert(
                search_id,
                ActiveSearch {
                    session_id: session.session_id.clone(),
                    cancelled: cancelled.clone(),
                },
            );
        }
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::PrepareWorkspaceSearch {
                session,
                request,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        let prepared = receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?;
        let body = match prepared {
            Ok(prepared) => match prepared.execute(&cancelled) {
                Ok(response) => ResponseBody::WorkspaceSearch(response),
                Err(error) => ResponseBody::Error(crate::state::protocol_error(error)),
            },
            Err(error) => ResponseBody::Error(crate::state::protocol_error(error)),
        };
        if let Ok(mut searches) = self.inner.searches.lock() {
            searches.remove(&search_id);
        }
        Ok(ResponseEnvelope { request_id, body })
    }

    fn execute_workspace_operation(
        &self,
        session: BackendSession,
        request_id: protocol_wire::RequestId,
        request: protocol_wire::WorkspaceOperationRequest,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        let changed = request.operation.is_mutation();
        let workspace_id = session.workspace_id.clone();
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::PrepareWorkspaceOperation {
                session: session.clone(),
                request,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        let prepared = receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?;
        let admitted = prepared.is_ok();
        let result = prepared.and_then(|operation| operation.execute());
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::CompleteWorkspaceOperation {
                workspace_id,
                changed,
                request_id,
                result,
                admitted,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive.recv().map_err(|_| BackendServiceError::Unavailable)
    }

    pub fn subscribe(
        &self,
        session: BackendSession,
    ) -> Result<BackendEventReceiver, BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::Subscribe { session, respond })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)
    }

    /// 拡張が発行する汎用イベントを Workspace へ publish する。拡張プロセスからの経路。
    ///
    /// 呼び出し元が実行中の拡張であることは呼び出し側が検証済みとし、ここでは
    /// extension_id が発行を許された拡張かだけを検証する。
    pub fn publish_extension_event(
        &self,
        workspace_id: WorkspaceId,
        extension_id: impl Into<String>,
        topic: impl Into<String>,
        payload: protocol_wire::ExtensionEventPayload,
    ) -> Result<protocol_wire::EventSequence, BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::PublishExtensionEvent {
                workspace_id,
                extension_id: extension_id.into(),
                topic: topic.into(),
                payload,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)
    }

    /// 拡張の Workspace 監視購読を登録し、購読開始時の初期 burst を受け取る receiver を返す。
    ///
    /// 購読すると直ちに `workspace.changed` と `files.changed` が 1 回ずつ届く。
    /// 拡張プロセスの再起動後に購読し直せば、同じ burst で再同期できる。
    pub fn subscribe_extension_watch(
        &self,
        extension_id: impl Into<String>,
        workspace_id: WorkspaceId,
    ) -> Result<BackendEventReceiver, BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::ExtensionWatchSubscribe {
                extension_id: extension_id.into(),
                workspace_id,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)
    }

    /// 拡張の監視購読を解除する。未購読でも成功として扱う（冪等）。
    pub fn unsubscribe_extension_watch(
        &self,
        extension_id: &str,
    ) -> Result<(), BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::ExtensionWatchUnsubscribe {
                extension_id: extension_id.to_owned(),
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .map_err(BackendServiceError::State)
    }

    pub fn dispatch_with_subscription(
        &self,
        session: BackendSession,
        request: RequestEnvelope,
        sink: Arc<dyn BackendEventSink>,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        if matches!(
            request.body,
            protocol_wire::RequestBody::WorkspaceExecute(_)
                | protocol_wire::RequestBody::WorkspaceSearch(_)
                | protocol_wire::RequestBody::WorkbenchPut(_)
        ) {
            return self.dispatch(session, request);
        }
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::DispatchWithSubscription {
                session,
                request,
                sink,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive.recv().map_err(|_| BackendServiceError::Unavailable)
    }

    pub fn disconnect(&self, session_id: SessionId) -> Result<(), BackendServiceError> {
        if let Ok(searches) = self.inner.searches.lock() {
            for search in searches.values() {
                if search.session_id == session_id {
                    search.cancelled.store(true, Ordering::Relaxed);
                }
            }
        }
        self.inner
            .sender()?
            .send(Command::Disconnect(session_id))
            .map_err(|_| BackendServiceError::Unavailable)
    }
}
