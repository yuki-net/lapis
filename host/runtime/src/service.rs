use std::{
    collections::HashMap,
    error::Error,
    fmt,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use client_api::git;
use client_api::{
    EventEnvelope, RequestEnvelope, ResponseBody, ResponseEnvelope, SessionId, WorkspaceId,
};

use crate::{
    BackendEventReceiver, BackendEventSink, BackendSession, BackendState, BackendStateError,
    WorkspaceRegistration, state::PublishedEvent,
};

/// Document の所有権解放と外部変更を回収する間隔。
const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(25);
const SUBSCRIBER_QUEUE_CAPACITY: usize = 256;

#[derive(Clone)]
pub struct BackendService {
    inner: Arc<ServiceInner>,
}

impl BackendService {
    /// Host内部の登録用。Git I/Oは正規状態workerの外で実行する。
    pub fn worktree_path(
        &self,
        workspace_id: WorkspaceId,
        worktree: editor_core::TaskId,
    ) -> Result<std::path::PathBuf, BackendServiceError> {
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::PrepareWorktreeLookup {
                workspace_id,
                worktree,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?
            .and_then(|lookup| lookup.execute())
            .map_err(BackendServiceError::State)
    }
    pub fn relocate_document(
        &self,
        source: WorkspaceId,
        destination: WorkspaceId,
        document_id: client_api::DocumentId,
        revision: client_api::Revision,
        path: client_api::WorkspaceRelativePath,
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
    pub fn start(mut state: BackendState) -> Result<Self, BackendServiceError> {
        let (sender, receiver) = mpsc::sync_channel(64);
        let git_sender = sender.clone();
        let git_publish: Arc<dyn Fn(WorkspaceId, String, git::GitSnapshot) + Send + Sync> =
            Arc::new(move |workspace_id, repository_id, status| {
                let _ = git_sender.send(Command::GitStatusChanged {
                    workspace_id,
                    repository_id,
                    status,
                });
            });
        state.start_git_updates(git_publish.clone());
        let thread = thread::Builder::new()
            .name("lapis-backend-state".to_owned())
            .spawn(move || run_worker(state, receiver, git_publish))
            .map_err(BackendServiceError::ThreadSpawn)?;
        Ok(Self {
            inner: Arc::new(ServiceInner {
                sender: Mutex::new(Some(sender)),
                thread: Mutex::new(Some(thread)),
                workbenches: Mutex::new(HashMap::new()),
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
        if let client_api::RequestBody::WorkbenchPut(ref put) = request.body {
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
        if let client_api::RequestBody::WorkspaceExecute(operation) = request.body {
            return self.execute_workspace_operation(session, request.request_id, operation);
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
        put: client_api::WorkbenchPutRequest,
        persistence: Arc<PersistedWorkbench>,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        use client_api::{RequestBody, WorkbenchGetRequest, WorkbenchPutResponse};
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
        let current: Option<workbench::ConversationViewState> =
            serde_json::from_value(snapshot.view.clone())
                .map_err(|_| BackendServiceError::Unavailable)?;
        let view = match workbench_state::parse_update_view(put.view, current.as_ref()) {
            Ok(view) => view,
            Err(error) => {
                return Ok(ResponseEnvelope {
                    request_id: request.request_id,
                    body: ResponseBody::Error(crate::state::protocol_error(error.into())),
                });
            }
        };
        if let Err(error) = workbench_state::validate_workspace(&view, &put.workspace_id) {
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
        let snapshot = workbench_state::snapshot(&saved)
            .map_err(|error| BackendServiceError::State(error.into()))?;
        Ok(ResponseEnvelope {
            request_id: request.request_id,
            body: ResponseBody::WorkbenchPut(WorkbenchPutResponse::Updated(snapshot)),
        })
    }

    fn execute_workspace_operation(
        &self,
        session: BackendSession,
        request_id: client_api::RequestId,
        request: client_api::WorkspaceOperationRequest,
    ) -> Result<ResponseEnvelope, BackendServiceError> {
        let changed = request.operation.is_mutation();
        let worktrees_changed = matches!(
            request.operation,
            client_api::WorkspaceOperation::CreateWorktree
                | client_api::WorkspaceOperation::DiscardWorktree { .. }
        );
        let workspace_id = session.workspace_id.clone();
        let removing = match &request.operation {
            client_api::WorkspaceOperation::DiscardWorktree { worktree_id } => {
                Some(worktree_id.clone())
            }
            _ => None,
        };
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::PrepareWorkspaceOperation {
                session,
                request,
                respond,
            })
            .map_err(|_| BackendServiceError::Unavailable)?;
        let prepared = receive
            .recv()
            .map_err(|_| BackendServiceError::Unavailable)?;
        let mut reserved = None;
        let admitted = prepared.is_ok();
        let result = prepared.and_then(|operation| {
            if let Some(id) = removing {
                let root =
                    self.worktree_path(workspace_id.clone(), id)
                        .map_err(|error| match error {
                            BackendServiceError::State(error) => error,
                            error => BackendStateError::Operation(error.to_string()),
                        })?;
                let (respond, receive) = mpsc::sync_channel(1);
                self.inner
                    .sender()
                    .map_err(|error| BackendStateError::Operation(error.to_string()))?
                    .send(Command::ReserveWorktreeRemoval {
                        root: root.clone(),
                        respond,
                    })
                    .map_err(|_| BackendStateError::Operation("Backend unavailable".into()))?;
                receive
                    .recv()
                    .map_err(|_| BackendStateError::Operation("Backend unavailable".into()))??;
                reserved = Some(root);
            }
            operation.execute()
        });
        let (respond, receive) = mpsc::sync_channel(1);
        self.inner
            .sender()?
            .send(Command::CompleteWorkspaceOperation {
                workspace_id,
                changed,
                worktrees_changed,
                request_id,
                result,
                reserved,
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
        payload: client_api::ExtensionEventPayload,
    ) -> Result<client_api::EventSequence, BackendServiceError> {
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
            client_api::RequestBody::WorkspaceExecute(_) | client_api::RequestBody::WorkbenchPut(_)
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
        self.inner
            .sender()?
            .send(Command::Disconnect(session_id))
            .map_err(|_| BackendServiceError::Unavailable)
    }
}

struct ServiceInner {
    sender: Mutex<Option<mpsc::SyncSender<Command>>>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
    workbenches: Mutex<HashMap<WorkspaceId, Arc<PersistedWorkbench>>>,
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
        saved: workbench::VersionedViewState,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    GitStatusChanged {
        workspace_id: WorkspaceId,
        repository_id: String,
        status: git::GitSnapshot,
    },
    ReserveWorktreeRemoval {
        root: std::path::PathBuf,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    PrepareWorktreeLookup {
        workspace_id: WorkspaceId,
        worktree: editor_core::TaskId,
        respond: mpsc::SyncSender<Result<crate::state::PreparedWorktreeLookup, BackendStateError>>,
    },
    PrepareWorkspaceOperation {
        session: BackendSession,
        request: client_api::WorkspaceOperationRequest,
        respond:
            mpsc::SyncSender<Result<crate::state::PreparedWorkspaceOperation, BackendStateError>>,
    },
    CompleteWorkspaceOperation {
        workspace_id: WorkspaceId,
        changed: bool,
        worktrees_changed: bool,
        request_id: client_api::RequestId,
        result: Result<client_api::WorkspaceOperationResponse, BackendStateError>,
        reserved: Option<std::path::PathBuf>,
        admitted: bool,
        respond: mpsc::SyncSender<ResponseEnvelope>,
    },
    RelocateDocument {
        source: WorkspaceId,
        destination: WorkspaceId,
        document_id: client_api::DocumentId,
        revision: client_api::Revision,
        path: client_api::WorkspaceRelativePath,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
    },
    RegisterWorkspace {
        registration: WorkspaceRegistration,
        respond: mpsc::SyncSender<Result<(), BackendStateError>>,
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
        payload: client_api::ExtensionEventPayload,
        respond: mpsc::SyncSender<Result<client_api::EventSequence, BackendStateError>>,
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

fn run_worker(
    mut state: BackendState,
    receiver: mpsc::Receiver<Command>,
    git_publish: Arc<dyn Fn(WorkspaceId, String, git::GitSnapshot) + Send + Sync>,
) {
    let mut subscribers = HashMap::<SessionId, Subscriber>::new();
    // 拡張の監視購読。Session とは別系列で、workspace.changed / files.changed /
    // document.saved だけを受け取る。
    let mut watchers = HashMap::<String, Subscriber>::new();
    loop {
        match receiver.recv_timeout(FALLBACK_POLL_INTERVAL) {
            Ok(Command::CommitWorkbench {
                workspace_id,
                expected,
                saved,
                respond,
            }) => match state.commit_saved_workbench(&workspace_id, expected, saved) {
                Ok(event) => {
                    publish_events(&mut subscribers, &mut watchers, vec![event]);
                    let _ = respond.send(Ok(()));
                }
                Err(error) => {
                    let _ = respond.send(Err(error));
                }
            },
            Ok(Command::GitStatusChanged {
                workspace_id,
                repository_id,
                status,
            }) => {
                if let Ok(Some(event)) =
                    state.publish_git_status(workspace_id, repository_id, status)
                {
                    publish_events(&mut subscribers, &mut watchers, vec![event]);
                }
            }
            Ok(Command::ReserveWorktreeRemoval { root, respond }) => {
                let _ = respond.send(state.reserve_worktree_removal(root));
            }
            Ok(Command::PrepareWorktreeLookup {
                workspace_id,
                worktree,
                respond,
            }) => {
                let _ = respond.send(state.prepare_worktree_lookup(&workspace_id, worktree));
            }
            Ok(Command::PrepareWorkspaceOperation {
                session,
                request,
                respond,
            }) => {
                let _ = respond.send(state.prepare_workspace_operation(&session, request));
            }
            Ok(Command::CompleteWorkspaceOperation {
                workspace_id,
                changed,
                worktrees_changed,
                request_id,
                result,
                reserved,
                admitted,
                respond,
            }) => {
                if admitted {
                    state.finish_workspace_operation(&workspace_id);
                }
                if let Some(root) = reserved {
                    state.release_worktree_removal(&root);
                }
                let outcome = state.complete_workspace_operation(
                    workspace_id,
                    changed,
                    worktrees_changed,
                    request_id,
                    result,
                );
                let _ = respond.send(outcome.response);
                publish_events(&mut subscribers, &mut watchers, outcome.events);
            }
            Ok(Command::RelocateDocument {
                source,
                destination,
                document_id,
                revision,
                path,
                respond,
            }) => {
                let result =
                    state.relocate_document(source, destination, document_id, revision, path);
                match result {
                    Ok(events) => {
                        publish_events(&mut subscribers, &mut watchers, events);
                        let _ = respond.send(Ok(()));
                    }
                    Err(error) => {
                        let _ = respond.send(Err(error));
                    }
                }
            }
            Ok(Command::RegisterWorkspace {
                registration,
                respond,
            }) => {
                let result = state.register_workspace(registration);
                if result.is_ok() {
                    state.start_git_updates(git_publish.clone());
                }
                let _ = respond.send(result);
            }
            Ok(Command::Dispatch {
                session,
                request,
                respond,
            }) => {
                let outcome = state.dispatch(&session, request);
                if !state.has_connected_session(&session.session_id) {
                    subscribers.remove(&session.session_id);
                }
                let _ = respond.send(outcome.response);
                publish_events(&mut subscribers, &mut watchers, outcome.events);
            }
            Ok(Command::DispatchWithSubscription {
                session,
                request,
                sink,
                respond,
            }) => {
                let outcome = state.dispatch(&session, request);
                if matches!(outcome.response.body, ResponseBody::WorkspaceConnect(_)) {
                    subscribers.insert(
                        session.session_id.clone(),
                        Subscriber {
                            workspace_id: session.workspace_id.clone(),
                            sink,
                        },
                    );
                } else if !state.has_connected_session(&session.session_id) {
                    subscribers.remove(&session.session_id);
                }
                let _ = respond.send(outcome.response);
                publish_events(&mut subscribers, &mut watchers, outcome.events);
            }
            Ok(Command::Subscribe { session, respond }) => {
                if let Err(error) = state.require_connected(&session) {
                    let _ = respond.send(Err(error));
                    continue;
                }
                let (sender, receiver) = mpsc::sync_channel(SUBSCRIBER_QUEUE_CAPACITY);
                subscribers.insert(
                    session.session_id,
                    Subscriber {
                        workspace_id: session.workspace_id,
                        sink: Arc::new(ChannelEventSink { sender }),
                    },
                );
                let _ = respond.send(Ok(BackendEventReceiver { receiver }));
            }
            Ok(Command::PublishExtensionEvent {
                workspace_id,
                extension_id,
                topic,
                payload,
                respond,
            }) => {
                let result =
                    state.publish_extension_event(&workspace_id, &extension_id, &topic, payload);
                match result {
                    Ok(event) => {
                        let sequence = event.event.event_sequence;
                        publish_events(&mut subscribers, &mut watchers, vec![event]);
                        let _ = respond.send(Ok(sequence));
                    }
                    Err(error) => {
                        let _ = respond.send(Err(error));
                    }
                }
            }
            Ok(Command::ExtensionWatchSubscribe {
                extension_id,
                workspace_id,
                respond,
            }) => {
                match state.require_watch_target(&extension_id, &workspace_id) {
                    Ok(watermark) => {
                        let (sender, receiver) = mpsc::sync_channel(SUBSCRIBER_QUEUE_CAPACITY);
                        let sink = Arc::new(ChannelEventSink { sender });
                        // 購読開始時の初期 burst。journal には載せず、購読した拡張にだけ届ける。
                        // 拡張プロセスが再起動して購読し直した場合も同じ burst で再同期する。
                        for body in [
                            client_api::EventBody::WorkspaceChanged {
                                workspace_id: workspace_id.clone(),
                            },
                            client_api::EventBody::FilesChanged {
                                workspace_id: workspace_id.clone(),
                            },
                        ] {
                            let _ = sink.try_send(EventEnvelope {
                                event_sequence: watermark,
                                body,
                            });
                        }
                        watchers.insert(extension_id, Subscriber { workspace_id, sink });
                        let _ = respond.send(Ok(BackendEventReceiver { receiver }));
                    }
                    Err(error) => {
                        let _ = respond.send(Err(error));
                    }
                }
            }
            Ok(Command::ExtensionWatchUnsubscribe {
                extension_id,
                respond,
            }) => {
                watchers.remove(&extension_id);
                let _ = respond.send(Ok(()));
            }
            Ok(Command::Disconnect(session_id)) => {
                let events = state.disconnect(&session_id);
                subscribers.remove(&session_id);
                publish_events(&mut subscribers, &mut watchers, events);
            }
            Ok(Command::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Ok(events) = state.poll_document_owners() {
            publish_events(&mut subscribers, &mut watchers, events);
        }
        if let Ok(events) = state.poll_external_changes() {
            publish_events(&mut subscribers, &mut watchers, events);
        }
    }
}

/// 拡張の監視購読へ転送する event の種類。既存の event をそのまま流す。
fn is_watch_event(body: &client_api::EventBody) -> bool {
    matches!(
        body,
        client_api::EventBody::WorkspaceChanged { .. }
            | client_api::EventBody::FilesChanged { .. }
            | client_api::EventBody::DocumentSaved { .. }
    )
}

fn publish_events(
    subscribers: &mut HashMap<SessionId, Subscriber>,
    watchers: &mut HashMap<String, Subscriber>,
    events: Vec<PublishedEvent>,
) {
    for published in events {
        subscribers.retain(|_, subscriber| {
            if subscriber.workspace_id != published.workspace_id {
                return true;
            }
            subscriber.sink.try_send(published.event.clone())
        });
        if is_watch_event(&published.event.body) {
            watchers.retain(|_, watcher| {
                if watcher.workspace_id != published.workspace_id {
                    return true;
                }
                watcher.sink.try_send(published.event.clone())
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_watch_event;
    use client_api::{DocumentId, EventBody, Revision, WorkspaceId};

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
            extension_id: "dev.example.git".into(),
            topic: "status.changed".into(),
            payload: client_api::ExtensionEventPayload::try_new(serde_json::json!({})).unwrap(),
        }));
    }
}

#[derive(Debug)]
pub enum BackendServiceError {
    ThreadSpawn(std::io::Error),
    State(BackendStateError),
    Rejected(client_api::ProtocolError),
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
