//! Host 側 Terminal セッションサービス。
//!
//! PTY は `TerminalHost` port だけを通して扱い、出力 bytes は `terminal-renderer` の
//! 画面モデルで差分へ変換する。Workspace 境界・画面サイズの優先権はこの service が
//! 所有し、変換した差分は終端ごとの読み取りスレッドから接続中の全 Client へ配信する。

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

use crate::session::{TerminalHost, process_info, sessions};
use protocol_terminal_renderer::{TerminalEngine, normalized_size};
use protocol_types::terminal::{
    TerminalError, TerminalEvent, TerminalId, TerminalOutput, TerminalProfile, TerminalProfileId,
    TerminalProfiles, TerminalRevision, TerminalSize, TerminalSnapshot, TerminalStatus,
};
use reader::{HostWriter, path_string, read_loop};

/// 1 回の読み取りで PTY から取り出す上限。`protocol_types::terminal_session_api` の
/// dispatch 上限に合わせる。
const MAX_READ_BYTES: u32 = 8 * 1024;
/// PTY 読み取りの待ち時間。この間隔でセッションの破棄を確認する。
const READ_WAIT_MS: u32 = 100;

/// 変換した Terminal の状態変化を接続中の全 Client へ渡す経路。
pub type OutputSink = Arc<dyn Fn(TerminalOutput) + Send + Sync>;

struct Live {
    workspace: String,
    cwd: PathBuf,
    id: TerminalId,
    engine: TerminalEngine,
    revision: TerminalRevision,
    /// PTY から次に読む位置。読み取りスレッドだけが進める。
    next: u64,
    /// 画面サイズの優先権を持つ Session。入力では切り替わる。
    owner: Option<String>,
    exited: bool,
    failed: bool,
    failure_reported: bool,
}

impl Live {
    fn status(&self) -> TerminalStatus {
        if self.exited {
            TerminalStatus::Exited
        } else if self.failed {
            TerminalStatus::Failed
        } else {
            TerminalStatus::Running
        }
    }

    fn snapshot(&self) -> TerminalSnapshot {
        TerminalSnapshot {
            id: self.id.clone(),
            cwd: self.cwd.clone(),
            status: self.status(),
            revision: self.revision,
            screen: self.engine.snapshot().clone(),
        }
    }

    /// 出力欠落の通知に載せる画面。scrollback は履歴であり、event の大きさを
    /// 表示中の行数だけで抑えるため含めない。
    fn pushed_snapshot(&self) -> TerminalSnapshot {
        let mut snapshot = self.snapshot();
        snapshot.screen.scrollback.clear();
        snapshot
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
    state: Arc<Mutex<State>>,
    sink: OutputSink,
}

impl TerminalService {
    pub fn new<H>(host: H, sink: OutputSink) -> Self
    where
        H: TerminalHost + Send + Sync + 'static,
    {
        Self {
            host: Arc::new(host),
            state: Arc::new(Mutex::new(State {
                sessions: BTreeMap::new(),
                reaping: Vec::new(),
            })),
            sink,
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, TerminalError> {
        self.state
            .lock()
            .map_err(|_| TerminalError::new("Terminal state lock failed"))
    }

    fn publish(&self, workspace: &str, terminal_id: &TerminalId, event: TerminalEvent) {
        (self.sink)(TerminalOutput {
            workspace: workspace.to_owned(),
            terminal_id: terminal_id.clone(),
            event,
        });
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

    /// 画面サイズの変更は優先権を持つ Session だけが行える。
    fn require_owner(session: &Live, caller: &str) -> Result<(), TerminalError> {
        if session
            .owner
            .as_deref()
            .is_some_and(|owner| owner != caller)
        {
            return Err(TerminalError::new(
                "Terminal の画面サイズは他の Session が優先しています",
            ));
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

    /// 端末ごとの PTY 読み取りを開始する。
    ///
    /// セッションが state から消えるまで読み続け、変換した差分を sink へ渡す。
    fn spawn_reader(&self, id: TerminalId) {
        let host = Arc::clone(&self.host);
        let state = Arc::clone(&self.state);
        let service = OutputSink::clone(&self.sink);
        let _ = std::thread::Builder::new()
            .name("snowfairy-terminal-reader".to_owned())
            .spawn(move || read_loop(host.as_ref(), &state, &service, &id));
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
                owner: Some(caller.to_owned()),
                exited: false,
                failed: false,
                failure_reported: false,
            },
        );
        drop(state);
        self.spawn_reader(id.clone());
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

    /// 現在の画面を返す。接続が切れた Client はここから復帰する。
    pub fn attach(
        &self,
        workspace: &str,
        id: &TerminalId,
    ) -> Result<TerminalSnapshot, TerminalError> {
        let mut state = self.lock()?;
        self.reap(&mut state);
        Ok(Self::session(&mut state, workspace, id)?.snapshot())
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

    /// 画面サイズの優先権を取得する。他の Client が持っていても奪う。
    pub fn claim(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
    ) -> Result<(), TerminalError> {
        let owner = {
            let mut state = self.lock()?;
            let session = Self::session(&mut state, workspace, id)?;
            session.owner = Some(caller.to_owned());
            session.owner.clone()
        };
        self.publish(workspace, id, TerminalEvent::Owner { owner });
        Ok(())
    }

    /// 画面サイズの優先権を手放す。他の Client が持っているなら拒否する。
    pub fn release(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
    ) -> Result<(), TerminalError> {
        let owner = {
            let mut state = self.lock()?;
            let session = Self::session(&mut state, workspace, id)?;
            if session
                .owner
                .as_deref()
                .is_some_and(|owner| owner != caller)
            {
                return Err(TerminalError::new(
                    "Terminal の画面サイズは他の Session が優先しています",
                ));
            }
            if session.owner.as_deref() == Some(caller) {
                session.owner = None;
            }
            session.owner.clone()
        };
        self.publish(workspace, id, TerminalEvent::Owner { owner });
        Ok(())
    }

    /// 切断した接続の優先権を解放する。PTY は残し、別の接続が再アタッチできる。
    pub fn release_session(&self, caller: &str) -> Result<(), TerminalError> {
        let mut released = Vec::new();
        {
            let mut state = self.lock()?;
            for session in state.sessions.values_mut() {
                if session.owner.as_deref() == Some(caller) {
                    session.owner = None;
                    released.push((session.workspace.clone(), session.id.clone()));
                }
            }
        }
        for (workspace, id) in released {
            self.publish(&workspace, &id, TerminalEvent::Owner { owner: None });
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

mod interaction;
mod reader;
#[cfg(test)]
mod tests;
