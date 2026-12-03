use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::{InvocationContext, Request, WORKSPACE_EVENT_OPERATION};

use super::worker::Worker;
use super::{
    Disconnects, Dispatch, HostCallHandler, MAX_WATCH_EVENTS_PER_POLL, POLL, REQUEST_TIMEOUT,
    RuntimeImage, SupervisorStatus, WATCH_EVENT_TIMEOUT, WatchEventQueue, update,
};

pub(super) fn supervise(
    executable: &Path,
    components: &[RuntimeImage],
    stop: mpsc::Receiver<()>,
    calls: mpsc::Receiver<Dispatch>,
    control: (&AtomicBool, &Mutex<Disconnects>, &WatchEventQueue),
    status: &Mutex<SupervisorStatus>,
    handler: Option<&dyn HostCallHandler>,
) {
    let (cancelled, disconnects, watch_events) = control;
    let mut retries = 0;
    loop {
        if cancelled.load(Ordering::Acquire) || stop.try_recv().is_ok() {
            return;
        }
        update(status, SupervisorStatus::Starting);
        let attempt = (|| -> Result<(), String> {
            let mut worker = Worker::spawn(executable)?;
            let handshake = worker.handshake(Some(cancelled))?;
            let mut active = Vec::new();
            let mut failed = BTreeMap::new();
            for entry in components {
                let component = &entry.image;
                if stop.try_recv().is_ok() {
                    worker.shutdown(handler);
                    return Ok(());
                }
                if entry.native && handshake.native_version.as_deref() != Some("1.0.0") {
                    failed.insert(component.id.clone(), "native ABI v1 is unsupported".into());
                    continue;
                }
                let request = if entry.native {
                    Request::ActivateNative {
                        id: component.id.clone(),
                        image: STANDARD.encode(&component.bytes),
                    }
                } else {
                    Request::Activate {
                        id: component.id.clone(),
                        component: STANDARD.encode(&component.bytes),
                        require_dispatch: component.require_dispatch,
                    }
                };
                let response = worker.request(
                    request,
                    REQUEST_TIMEOUT,
                    Some(cancelled),
                    handler,
                    Some(&component.id),
                )?;
                if response.ok {
                    active.push(component.id.clone());
                    worker.active.push(component.id.clone());
                } else {
                    if let Some(handler) = handler {
                        handler.release(Some(&component.id));
                    }
                    failed.insert(
                        component.id.clone(),
                        response
                            .error
                            .unwrap_or_else(|| "拡張を起動できません".into()),
                    );
                }
            }
            update(
                status,
                SupervisorStatus::Running {
                    pid: worker.child.id(),
                    active,
                    failed,
                },
            );
            loop {
                match stop.recv_timeout(POLL) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        worker.shutdown(handler);
                        return Ok(());
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                let notification = disconnects.lock().ok().and_then(|mut events| events.pop());
                if let Some((operation, context)) = notification {
                    let targets: Vec<_> = components
                        .iter()
                        .filter(|entry| {
                            entry.image.require_dispatch && worker.active.contains(&entry.image.id)
                        })
                        .map(|entry| entry.image.id.clone())
                        .collect();
                    for id in targets {
                        let _ = worker.request(
                            Request::Dispatch {
                                id: id.clone(),
                                operation: operation.into(),
                                payload: "{}".into(),
                                context: context.clone(),
                            },
                            REQUEST_TIMEOUT,
                            Some(cancelled),
                            handler,
                            Some(&id),
                        )?;
                    }
                }
                // Workspace 監視通知は送信失敗を worker の再起動に繋げない。
                //対象が active でなければ単に落ちる。
                if let Ok(mut queue) = watch_events.lock() {
                    for _ in 0..MAX_WATCH_EVENTS_PER_POLL {
                        let Some((extension, payload)) = queue.pop_front() else {
                            break;
                        };
                        if !components.iter().any(|entry| {
                            entry.image.id == extension
                                && entry.image.require_dispatch
                                && worker.active.contains(&extension)
                        }) {
                            continue;
                        }
                        let _ = worker.request(
                            Request::Dispatch {
                                id: extension.clone(),
                                operation: WORKSPACE_EVENT_OPERATION.into(),
                                payload,
                                context: InvocationContext {
                                    session: "host-internal".into(),
                                    workspace: "host".into(),
                                },
                            },
                            WATCH_EVENT_TIMEOUT,
                            Some(cancelled),
                            handler,
                            Some(&extension),
                        );
                    }
                }
                if let Ok(call) = calls.try_recv() {
                    if call.abandoned.load(Ordering::Acquire) {
                        continue;
                    }
                    if !worker.supports_dispatch {
                        let _ = call
                            .reply
                            .send(Err("extension host does not support dispatch v1".into()));
                        continue;
                    }
                    if !worker.active.contains(&call.id) {
                        let _ = call.reply.send(Err("extension is not active".into()));
                        continue;
                    }
                    let result = worker.request(
                        Request::Dispatch {
                            id: call.id.clone(),
                            operation: call.operation,
                            payload: call.payload,
                            context: call.context,
                        },
                        REQUEST_TIMEOUT,
                        Some(cancelled),
                        handler,
                        Some(&call.id),
                    );
                    match result {
                        Ok(response) => {
                            let outcome = if response.ok {
                                response
                                    .result
                                    .ok_or("dispatch response missing result".to_owned())
                            } else {
                                Err(response
                                    .error
                                    .unwrap_or_else(|| "dispatch failed".to_owned()))
                            };
                            let _ = call.reply.send(outcome);
                        }
                        Err(error) => {
                            let _ = call.reply.send(Err(error.clone()));
                            return Err(error);
                        }
                    }
                }
                if let Some(exit) = worker.child.try_wait().map_err(|error| error.to_string())? {
                    return Err(format!("拡張ホストが終了しました: {exit}"));
                }
            }
        })();
        if let Some(handler) = handler {
            handler.release(None);
        }
        if cancelled.load(Ordering::Acquire) {
            return;
        }
        match attempt {
            Ok(()) => return,
            Err(reason) if retries == 0 => {
                retries += 1;
                eprintln!("{reason}。拡張ホストを再起動します");
            }
            Err(reason) => {
                update(status, SupervisorStatus::Stopped { reason });
                return;
            }
        }
    }
}
