//! Host 側 Terminal セッションサービス。
//!
//! PTY は `TerminalHost` port だけを通して扱い、出力 bytes は `terminal-renderer` の
//! 画面モデルで差分へ変換する。Workspace 境界・操作権・接続ごとの読み取り位置は
//! この service が所有する。Desktop の in-process Host とリモート接続は同じ service
//! を使い、接続経路だけが違う。

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use crate::session::{TerminalHost, process_info, sessions};
use protocol_terminal_renderer::{TerminalEngine, normalized_size};
use protocol_types::terminal::{
    TerminalDelta, TerminalError, TerminalId, TerminalProfile, TerminalProfileId, TerminalProfiles,
    TerminalRevision, TerminalSize, TerminalSnapshot, TerminalStatus,
};

/// 保持する差分の上限。これより古い読み取り位置は snapshot で再同期する。
pub(super) const MAX_DELTA_HISTORY: usize = 128;
/// 1 回の読み取りで受け取る上限。`protocol_types::terminal_session_api` の dispatch 上限に合わせる。
pub(super) const MAX_READ_BYTES: u32 = 8 * 1024;

/// 接続ごとの読み取り位置と、最後に通知した操作権。
struct Reader {
    revision: TerminalRevision,
    owner: Option<Option<String>>,
}

struct Live {
    workspace: String,
    cwd: PathBuf,
    id: TerminalId,
    engine: TerminalEngine,
    revision: TerminalRevision,
    next: u64,
    history: VecDeque<TerminalDelta>,
    readers: HashMap<String, Reader>,
    owner: Option<String>,
    exited: bool,
    failed: bool,
    failure_reported: bool,
}

impl Live {
    fn snapshot(&self) -> TerminalSnapshot {
        TerminalSnapshot {
            id: self.id.clone(),
            cwd: self.cwd.clone(),
            status: if self.exited {
                TerminalStatus::Exited
            } else if self.failed {
                TerminalStatus::Failed
            } else {
                TerminalStatus::Running
            },
            revision: self.revision,
            screen: self.engine.snapshot().clone(),
        }
    }
}

struct State {
    sessions: BTreeMap<String, Live>,
    /// 終了後に `forget` できなかった PTY。次の操作で回収を再試行する。
    reaping: Vec<String>,
}

/// Workspace ごとの Terminal セッション。`Arc` で共有する。
pub struct TerminalService {
    host: Arc<dyn TerminalHost + Send + Sync>,
    state: Mutex<State>,
}

impl TerminalService {
    pub fn new<H>(host: H) -> Self
    where
        H: TerminalHost + Send + Sync + 'static,
    {
        Self {
            host: Arc::new(host),
            state: Mutex::new(State {
                sessions: BTreeMap::new(),
                reaping: Vec::new(),
            }),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, TerminalError> {
        self.state
            .lock()
            .map_err(|_| TerminalError::new("Terminal state lock failed"))
    }

    fn reap(&self, state: &mut State) {
        let host = Arc::clone(&self.host);
        state.reaping.retain(|id| host.forget(id).is_err());
    }

    fn session<'a>(
        state: &'a mut State,
        workspace: &str,
        id: &TerminalId,
    ) -> Result<&'a mut Live, TerminalError> {
        state
            .sessions
            .get_mut(id.as_str())
            .filter(|session| session.workspace == workspace)
            .ok_or_else(|| TerminalError::new("Terminal session is not attached"))
    }

    fn require_owner(session: &Live, caller: &str) -> Result<(), TerminalError> {
        if session
            .owner
            .as_deref()
            .is_some_and(|owner| owner != caller)
        {
            return Err(TerminalError::new("Terminal is owned by another session"));
        }
        Ok(())
    }

    fn close(&self, state: &mut State, id: &str) -> Result<(), TerminalError> {
        self.host.kill(id).map_err(TerminalError::new)?;
        self.host.detach(id).map_err(TerminalError::new)?;
        state.sessions.remove(id);
        state.reaping.push(id.to_owned());
        self.reap(state);
        Ok(())
    }

    fn profiles(&self) -> Result<TerminalProfiles, TerminalError> {
        let information = self.host.information().map_err(TerminalError::new)?;
        let mut profiles = match information.pty {
            process_info::PtyKind::Conpty => {
                vec![TerminalProfile::new("cmd", "Command Prompt", "cmd.exe").with_args(["/D"])]
            }
            process_info::PtyKind::Posix => vec![
                TerminalProfile::new("bash", "bash", "bash"),
                TerminalProfile::new("zsh", "zsh", "zsh"),
                TerminalProfile::new("fish", "fish", "fish"),
                TerminalProfile::new("pwsh", "PowerShell", "pwsh"),
            ],
        };
        let default = match information.pty {
            process_info::PtyKind::Conpty => "powershell",
            process_info::PtyKind::Posix => "login-shell",
        };
        profiles.insert(
            0,
            TerminalProfile {
                id: TerminalProfileId::new(default),
                name: if default == "powershell" {
                    "PowerShell"
                } else {
                    "Login Shell"
                }
                .to_owned(),
                program: information.default_shell.program,
                args: information.default_shell.arguments,
                env: Default::default(),
            },
        );
        Ok(TerminalProfiles::new(
            profiles,
            Some(TerminalProfileId::new(default)),
        ))
    }

    /// Host が許可する profile で Terminal を開始する。
    pub fn start(
        &self,
        workspace: &str,
        caller: &str,
        cwd: &Path,
        columns: u16,
        rows: u16,
        profile: Option<&TerminalProfileId>,
    ) -> Result<TerminalId, TerminalError> {
        if workspace.is_empty() || caller.is_empty() {
            return Err(TerminalError::new("missing authenticated context"));
        }
        let profiles = self.profiles()?;
        let profile = crate::session::resolve_profile(&profiles, profile)?
            .ok_or_else(|| TerminalError::new("No Terminal profile is available"))?
            .clone();
        let size = normalized_size(TerminalSize::new(columns, rows));
        let pty = self
            .host
            .spawn(&sessions::SpawnRequest {
                program: profile.program.clone(),
                arguments: profile.args.clone(),
                environment: profile
                    .env
                    .iter()
                    .map(|(name, value)| sessions::EnvironmentEntry {
                        name: name.clone(),
                        value: value.clone(),
                    })
                    .collect(),
                working_directory: path_string(cwd)?,
                initial_size: sessions::Size {
                    columns: size.columns,
                    rows: size.rows,
                },
            })
            .map_err(TerminalError::new)?;
        if let Err(error) = self.host.attach(&pty) {
            let _ = self.host.kill(&pty);
            let _ = self.host.detach(&pty);
            return Err(TerminalError::new(error));
        }
        let id = TerminalId::new(pty.clone());
        let engine = TerminalEngine::new(
            size,
            Box::new(HostWriter {
                host: Arc::clone(&self.host),
                id: pty,
            }),
        );
        let mut state = self.lock()?;
        self.reap(&mut state);
        state.sessions.insert(
            id.as_str().to_owned(),
            Live {
                workspace: workspace.to_owned(),
                cwd: cwd.to_owned(),
                id: id.clone(),
                engine,
                revision: 0,
                next: 0,
                history: VecDeque::new(),
                readers: HashMap::new(),
                owner: Some(caller.to_owned()),
                exited: false,
                failed: false,
                failure_reported: false,
            },
        );
        Ok(id)
    }

    /// Host が許可する profile 一覧。
    pub fn profiles_for(
        &self,
        workspace: &str,
        _cwd: &Path,
    ) -> Result<TerminalProfiles, TerminalError> {
        if workspace.is_empty() {
            return Err(TerminalError::new("missing authenticated context"));
        }
        self.profiles()
    }

    /// この Workspace で稼働中の Terminal。接続先を問わず同じ一覧を返す。
    pub fn list(
        &self,
        workspace: &str,
        _cwd: &Path,
    ) -> Result<Vec<TerminalSnapshot>, TerminalError> {
        if workspace.is_empty() {
            return Err(TerminalError::new("missing authenticated context"));
        }
        let mut state = self.lock()?;
        self.reap(&mut state);
        Ok(state
            .sessions
            .values()
            .filter(|session| session.workspace == workspace)
            .map(Live::snapshot)
            .collect())
    }

    /// 指定されたディレクトリ以下で稼働中の Terminal があるかを返す。
    pub fn active_in(&self, root: &Path) -> Result<bool, TerminalError> {
        let mut state = self.lock()?;
        self.reap(&mut state);
        Ok(state
            .sessions
            .values()
            .any(|session| !session.exited && session.cwd.starts_with(root)))
    }

    /// 再接続した Client へ現在の画面を返す。読み取り位置は現在の版に合わせる。
    pub fn attach(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
    ) -> Result<TerminalSnapshot, TerminalError> {
        let mut state = self.lock()?;
        self.reap(&mut state);
        let session = Self::session(&mut state, workspace, id)?;
        session.readers.insert(
            caller.to_owned(),
            Reader {
                revision: session.revision,
                owner: None,
            },
        );
        Ok(session.snapshot())
    }
}

impl TerminalService {
    pub fn terminate(
        &self,
        workspace: &str,
        _caller: &str,
        id: &TerminalId,
    ) -> Result<(), TerminalError> {
        let mut state = self.lock()?;
        Self::session(&mut state, workspace, id)?;
        self.close(&mut state, id.as_str())
    }

    /// 操作権を取得する。他の Client が所有中でも奪う。
    pub fn claim(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
    ) -> Result<(), TerminalError> {
        let mut state = self.lock()?;
        let session = Self::session(&mut state, workspace, id)?;
        session.owner = Some(caller.to_owned());
        Ok(())
    }

    /// 操作権を手放す。他の Client が所有中なら拒否する。
    pub fn release(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
    ) -> Result<(), TerminalError> {
        let mut state = self.lock()?;
        let session = Self::session(&mut state, workspace, id)?;
        if session
            .owner
            .as_deref()
            .is_some_and(|owner| owner != caller)
        {
            return Err(TerminalError::new("Terminal is owned by another session"));
        }
        if session.owner.as_deref() == Some(caller) {
            session.owner = None;
        }
        Ok(())
    }

    /// 切断した接続の操作権を解放する。PTY は残し、別の接続が再アタッチできる。
    pub fn release_session(&self, caller: &str) -> Result<(), TerminalError> {
        let mut state = self.lock()?;
        for session in state.sessions.values_mut() {
            if session.owner.as_deref() == Some(caller) {
                session.owner = None;
            }
            session.readers.remove(caller);
        }
        Ok(())
    }

    /// Workspace の Terminal を終了する。Workspace の破棄時に使う。
    pub fn close_workspace(&self, workspace: &str) -> Result<(), TerminalError> {
        let mut state = self.lock()?;
        let ids = state
            .sessions
            .iter()
            .filter(|(_, session)| session.workspace == workspace)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.close(&mut state, &id)?;
        }
        Ok(())
    }
}

struct HostWriter {
    host: Arc<dyn TerminalHost + Send + Sync>,
    id: String,
}

impl Write for HostWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.host.write(&self.id, data).map_err(io::Error::other)?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn path_string(path: &Path) -> Result<String, TerminalError> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| TerminalError::new("Terminal working directory is not UTF-8"))
}

mod interaction;
#[cfg(test)]
mod tests;
