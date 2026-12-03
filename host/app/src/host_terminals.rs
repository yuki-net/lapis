//! Host が所有する Terminal の Client 向け接続。
//!
//! in-process Host は同じ process の `TerminalService` を直接呼び、リモート接続は
//! `RequestBody::Terminal` を送る。要求は Workspace と Workspace 相対 path だけを
//! 運び、応答の snapshot は Client 側の path へ戻してから UI へ渡す。

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use host_local_terminal::TerminalService;
use protocol_wire::{
    RequestBody, ResponseBody, TerminalEvent, TerminalId, TerminalInput, TerminalProfileId,
    TerminalProfiles, TerminalRequest, TerminalResponse, TerminalSnapshot, WorkspaceId,
    WorkspaceRelativePath,
};

use crate::{BackendClient, BackendHost, features::Connections};

/// in-process Host の Terminal を操作する呼び出し元。Desktop は 1 process で共有する。
const EMBEDDED: &str = "embedded";

struct Located {
    workspace: WorkspaceId,
    /// Client から見た Workspace root。応答の snapshot をこの下へ戻す。
    root: PathBuf,
    relative: Option<WorkspaceRelativePath>,
}

pub(super) struct HostTerminals {
    host: BackendClient,
    connections: Connections,
    embedded: Option<Arc<TerminalService>>,
    /// Terminal は Workspace を引数に取らない操作を持つため、開始・attach で対応を覚える。
    sessions: Mutex<BTreeMap<String, Located>>,
    /// 稼働中の Terminal 数。changes() の通知を続けるかの判断にだけ使う。
    count: Arc<AtomicUsize>,
    notification_pending: Arc<AtomicBool>,
    changes: Mutex<Option<futures_channel::mpsc::UnboundedReceiver<()>>>,
    _lifetime: Arc<()>,
}

impl HostTerminals {
    pub fn new(host: BackendClient) -> Self {
        let embedded = host.embedded_host().map(BackendHost::terminals_service);
        let count = Arc::new(AtomicUsize::new(0));
        let pending = Arc::new(AtomicBool::new(false));
        let lifetime = Arc::new(());
        let weak = Arc::downgrade(&lifetime);
        let thread_count = Arc::clone(&count);
        let thread_pending = Arc::clone(&pending);
        let (sender, receiver) = futures_channel::mpsc::unbounded();
        // UI は changes() を購読して poll する。Wire には通知を載せないため、
        // Terminal が存在する間だけ 100ms 間隔で 1 回分の通知を送る。
        std::thread::spawn(move || {
            while weak.upgrade().is_some() {
                if thread_count.load(Ordering::Acquire) > 0
                    && !thread_pending.swap(true, Ordering::AcqRel)
                    && sender.unbounded_send(()).is_err()
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Self {
            connections: Connections::new(host.clone()),
            host,
            embedded,
            sessions: Mutex::new(BTreeMap::new()),
            count,
            notification_pending: pending,
            changes: Mutex::new(Some(receiver)),
            _lifetime: lifetime,
        }
    }

    /// `cwd` から Workspace と Workspace 相対 path を解決する。
    fn locate(&self, cwd: &Path) -> Result<Located, protocol_types::terminal::TerminalError> {
        let cwd = self
            .host
            .normalize_path(cwd)
            .map_err(|error| protocol_types::terminal::TerminalError::new(error.to_string()))?;
        let roots = self
            .host
            .roots()
            .map_err(|error| protocol_types::terminal::TerminalError::new(error.to_string()))?;
        let found = roots
            .into_iter()
            .filter(|(root, _)| cwd.starts_with(root))
            .max_by_key(|(root, _)| root.components().count());
        let (root, workspace) = match found {
            Some((root, workspace)) => (root, workspace),
            None => self
                .host
                .workspace_for_directory(&cwd)
                .map_err(|error| protocol_types::terminal::TerminalError::new(error.to_string()))?,
        };
        let relative = cwd
            .strip_prefix(&root)
            .ok()
            .and_then(|path| WorkspaceRelativePath::from_path(path).ok());
        Ok(Located {
            workspace,
            root,
            relative,
        })
    }

    fn remember(
        &self,
        id: &TerminalId,
        located: &Located,
    ) -> Result<(), protocol_types::terminal::TerminalError> {
        let mut sessions = self.sessions.lock().map_err(|_| {
            protocol_types::terminal::TerminalError::new("Terminal state lock failed")
        })?;
        let previous = sessions.insert(
            id.as_str().to_owned(),
            Located {
                workspace: located.workspace.clone(),
                root: located.root.clone(),
                relative: None,
            },
        );
        if previous.is_none() {
            self.count.fetch_add(1, Ordering::Release);
        }
        Ok(())
    }

    fn session(&self, id: &TerminalId) -> Result<Located, protocol_types::terminal::TerminalError> {
        self.sessions
            .lock()
            .map_err(|_| {
                protocol_types::terminal::TerminalError::new("Terminal state lock failed")
            })?
            .get(id.as_str())
            .map(|located| Located {
                workspace: located.workspace.clone(),
                root: located.root.clone(),
                relative: None,
            })
            .ok_or_else(|| protocol_types::terminal::TerminalError::new("Terminal is not attached"))
    }

    fn request(
        &self,
        workspace: &WorkspaceId,
        request: TerminalRequest,
    ) -> Result<TerminalResponse, protocol_types::terminal::TerminalError> {
        let client = self
            .connections
            .connect(workspace.clone())
            .map_err(protocol_types::terminal::TerminalError::new)?;
        match client
            .request(RequestBody::Terminal(request))
            .map_err(|error| protocol_types::terminal::TerminalError::new(error.to_string()))?
        {
            ResponseBody::Terminal(response) => Ok(response),
            ResponseBody::Error(error) => Err(protocol_types::terminal::TerminalError::new(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(unexpected()),
        }
    }
}

fn unexpected() -> protocol_types::terminal::TerminalError {
    protocol_types::terminal::TerminalError::new("Unexpected terminal response")
}

/// Host が送る Workspace 相対 path を Client の path へ戻す。
fn client_path(root: &Path, relative: &Path) -> PathBuf {
    if relative.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(relative)
    }
}

fn rebase_snapshot(mut snapshot: TerminalSnapshot, root: &Path) -> TerminalSnapshot {
    snapshot.cwd = client_path(root, &snapshot.cwd);
    snapshot
}

fn rebase_event(event: TerminalEvent, root: &Path) -> TerminalEvent {
    match event {
        TerminalEvent::Snapshot(snapshot) => {
            TerminalEvent::Snapshot(rebase_snapshot(snapshot, root))
        }
        other => other,
    }
}

impl protocol_types::terminal::TerminalBackend for HostTerminals {
    fn start(
        &self,
        cwd: &Path,
        columns: u16,
        rows: u16,
    ) -> Result<TerminalId, protocol_types::terminal::TerminalError> {
        self.start_profile(cwd, columns, rows, None)
    }

    fn start_profile(
        &self,
        cwd: &Path,
        columns: u16,
        rows: u16,
        profile: Option<&TerminalProfileId>,
    ) -> Result<TerminalId, protocol_types::terminal::TerminalError> {
        let located = self.locate(cwd)?;
        let id = match &self.embedded {
            Some(service) => service.start(
                located.workspace.as_str(),
                EMBEDDED,
                cwd,
                columns,
                rows,
                profile,
            )?,
            None => {
                let response = self.request(
                    &located.workspace,
                    TerminalRequest::StartProfile {
                        workspace_id: located.workspace.clone(),
                        cwd: located.relative.clone(),
                        columns,
                        rows,
                        profile: profile.cloned(),
                    },
                )?;
                let TerminalResponse::Started { id } = response else {
                    return Err(unexpected());
                };
                id
            }
        };
        self.remember(&id, &located)?;
        Ok(id)
    }

    fn profiles(
        &self,
        cwd: &Path,
    ) -> Result<TerminalProfiles, protocol_types::terminal::TerminalError> {
        let located = self.locate(cwd)?;
        match &self.embedded {
            Some(service) => service.profiles_for(located.workspace.as_str(), cwd),
            None => {
                let response = self.request(
                    &located.workspace,
                    TerminalRequest::Profiles {
                        workspace_id: located.workspace.clone(),
                        cwd: located.relative.clone(),
                    },
                )?;
                let TerminalResponse::Profiles { profiles } = response else {
                    return Err(unexpected());
                };
                Ok(profiles)
            }
        }
    }

    fn list(
        &self,
        cwd: &Path,
    ) -> Result<Vec<TerminalSnapshot>, protocol_types::terminal::TerminalError> {
        let located = self.locate(cwd)?;
        match &self.embedded {
            Some(service) => service.list(located.workspace.as_str(), cwd),
            None => {
                let response = self.request(
                    &located.workspace,
                    TerminalRequest::List {
                        workspace_id: located.workspace.clone(),
                        cwd: located.relative.clone(),
                    },
                )?;
                let TerminalResponse::Sessions { sessions } = response else {
                    return Err(unexpected());
                };
                let sessions = sessions
                    .into_iter()
                    .map(|snapshot| {
                        self.remember(&snapshot.id, &located).ok();
                        rebase_snapshot(snapshot, &located.root)
                    })
                    .collect();
                Ok(sessions)
            }
        }
    }

    fn attach(
        &self,
        cwd: &Path,
        id: &TerminalId,
    ) -> Result<TerminalSnapshot, protocol_types::terminal::TerminalError> {
        let located = self.locate(cwd)?;
        let snapshot = match &self.embedded {
            Some(service) => service.attach(located.workspace.as_str(), EMBEDDED, id)?,
            None => {
                let response = self.request(
                    &located.workspace,
                    TerminalRequest::Attach {
                        workspace_id: located.workspace.clone(),
                        cwd: located.relative.clone(),
                        id: id.clone(),
                    },
                )?;
                let TerminalResponse::Attached { snapshot } = response else {
                    return Err(unexpected());
                };
                rebase_snapshot(snapshot, &located.root)
            }
        };
        self.remember(id, &located)?;
        Ok(snapshot)
    }

    fn input(
        &self,
        id: &TerminalId,
        input: &TerminalInput,
    ) -> Result<(), protocol_types::terminal::TerminalError> {
        let located = self.session(id)?;
        match &self.embedded {
            Some(service) => service.input(located.workspace.as_str(), EMBEDDED, id, input),
            None => self.complete(TerminalRequest::Input {
                workspace_id: located.workspace,
                id: id.clone(),
                input: input.clone(),
            }),
        }
    }

    fn resize(
        &self,
        id: &TerminalId,
        columns: u16,
        rows: u16,
    ) -> Result<(), protocol_types::terminal::TerminalError> {
        let located = self.session(id)?;
        match &self.embedded {
            Some(service) => {
                service.resize(located.workspace.as_str(), EMBEDDED, id, columns, rows)
            }
            None => self.complete(TerminalRequest::Resize {
                workspace_id: located.workspace,
                id: id.clone(),
                columns,
                rows,
            }),
        }
    }

    fn poll(
        &self,
        id: &TerminalId,
    ) -> Result<Vec<TerminalEvent>, protocol_types::terminal::TerminalError> {
        self.notification_pending.store(false, Ordering::Release);
        let located = self.session(id)?;
        match &self.embedded {
            Some(service) => service.poll(located.workspace.as_str(), EMBEDDED, id),
            None => {
                let response = self.request(
                    &located.workspace,
                    TerminalRequest::Poll {
                        workspace_id: located.workspace.clone(),
                        id: id.clone(),
                    },
                )?;
                let TerminalResponse::Events { events } = response else {
                    return Err(unexpected());
                };
                Ok(events
                    .into_iter()
                    .map(|event| rebase_event(event, &located.root))
                    .collect())
            }
        }
    }

    fn terminate(&self, id: &TerminalId) -> Result<(), protocol_types::terminal::TerminalError> {
        let located = self.session(id)?;
        match &self.embedded {
            Some(service) => service.terminate(located.workspace.as_str(), EMBEDDED, id),
            None => self.complete(TerminalRequest::Terminate {
                workspace_id: located.workspace,
                id: id.clone(),
            }),
        }?;
        if let Ok(mut sessions) = self.sessions.lock()
            && sessions.remove(id.as_str()).is_some()
        {
            self.count.fetch_sub(1, Ordering::Release);
        }
        Ok(())
    }

    fn caller_id(&self) -> Option<String> {
        // in-process Host は固定の caller で操作する。リモート接続では接続の Session が caller になる。
        if self.embedded.is_some() {
            return Some(EMBEDDED.to_owned());
        }
        self.connections
            .session_id()
            .map(|session| session.as_str().to_owned())
    }

    fn claim(&self, id: &TerminalId) -> Result<(), protocol_types::terminal::TerminalError> {
        let located = self.session(id)?;
        match &self.embedded {
            Some(service) => service.claim(located.workspace.as_str(), EMBEDDED, id),
            None => self.complete(TerminalRequest::Claim {
                workspace_id: located.workspace,
                id: id.clone(),
            }),
        }
    }

    fn release(&self, id: &TerminalId) -> Result<(), protocol_types::terminal::TerminalError> {
        let located = self.session(id)?;
        match &self.embedded {
            Some(service) => service.release(located.workspace.as_str(), EMBEDDED, id),
            None => self.complete(TerminalRequest::Release {
                workspace_id: located.workspace,
                id: id.clone(),
            }),
        }
    }

    fn changes(&self) -> Option<futures_channel::mpsc::UnboundedReceiver<()>> {
        self.changes.lock().ok()?.take()
    }
}

impl HostTerminals {
    fn complete(
        &self,
        request: TerminalRequest,
    ) -> Result<(), protocol_types::terminal::TerminalError> {
        let workspace = request.workspace_id().clone();
        match self.request(&workspace, request)? {
            TerminalResponse::Completed => Ok(()),
            _ => Err(unexpected()),
        }
    }
}

mod remote;
#[cfg(test)]
mod tests;

pub(crate) use remote::dispatch;
