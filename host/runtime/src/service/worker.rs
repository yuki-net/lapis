use std::{
    collections::HashMap,
    sync::{Arc, mpsc},
};

use protocol_wire::{EventEnvelope, ResponseBody, SessionId};

use crate::{BackendEventReceiver, BackendEventSink, BackendState, state::PublishedEvent};

use super::{
    ChannelEventSink, Command, FALLBACK_POLL_INTERVAL, SUBSCRIBER_QUEUE_CAPACITY, Subscriber,
};

pub(super) fn run_worker(mut state: BackendState, receiver: mpsc::Receiver<Command>) {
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
            Ok(Command::ReserveWorktreeRemoval { root, respond }) => {
                let _ = respond.send(state.reserve_worktree_removal(root));
            }
            Ok(Command::ReleaseWorktreeRemoval { root, respond }) => {
                state.release_worktree_removal(&root);
                let _ = respond.send(());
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
                request_id,
                result,
                admitted,
                respond,
            }) => {
                if admitted {
                    state.finish_workspace_operation(&workspace_id);
                }
                let outcome =
                    state.complete_workspace_operation(workspace_id, changed, request_id, result);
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
                let _ = respond.send(result);
            }
            Ok(Command::PrepareWorkspaceSearch {
                session,
                request,
                respond,
            }) => {
                let _ = respond.send(state.prepare_workspace_search(&session, request));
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
                let _ = respond.send(Ok(BackendEventReceiver::from_receiver(receiver)));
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
                    Ok((events, sequence)) => {
                        publish_events(&mut subscribers, &mut watchers, events);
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
                            protocol_wire::EventBody::WorkspaceChanged {
                                workspace_id: workspace_id.clone(),
                            },
                            protocol_wire::EventBody::FilesChanged {
                                workspace_id: workspace_id.clone(),
                            },
                        ] {
                            let _ = sink.try_send(EventEnvelope {
                                event_sequence: watermark,
                                body,
                            });
                        }
                        watchers.insert(extension_id, Subscriber { workspace_id, sink });
                        let _ = respond.send(Ok(BackendEventReceiver::from_receiver(receiver)));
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
pub(super) fn is_watch_event(body: &protocol_wire::EventBody) -> bool {
    matches!(
        body,
        protocol_wire::EventBody::WorkspaceChanged { .. }
            | protocol_wire::EventBody::FilesChanged { .. }
            | protocol_wire::EventBody::DocumentSaved { .. }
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
