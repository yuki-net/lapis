use super::*;
use protocol_types::terminal_session_api::v1::{
    self, Exit, IdRequest, ListRequest, ListResponse, ReadRequest, ReadResponse, ResizeRequest,
    Session as SessionInfo, StartRequest, StartResponse, WriteRequest,
};
use serde_json::Value;
use sessions::{EnvironmentEntry, Size, SpawnRequest};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// 旧 Terminal 拡張のディスパッチ経路。現在の Host は `TerminalService` を使う。
#[cfg(test)]
struct Session {
    pty_id: String,
    attached: bool,
    columns: u16,
    rows: u16,
    working_directory: String,
    workspace: String,
    owner: Option<String>,
    last_activity: Instant,
}

/// 旧 Terminal 拡張のディスパッチ経路。現在の Host は `TerminalService` を使う。
#[cfg(test)]
pub(super) struct TerminalLogic {
    host: Box<dyn TerminalHost>,
    sessions: BTreeMap<String, Session>,
}

#[cfg(test)]
fn decode<T: serde::de::DeserializeOwned>(payload: &str) -> Result<T, String> {
    serde_json::from_str(payload).map_err(|_| "invalid terminal request".to_owned())
}

#[cfg(test)]
fn encode<T: serde::Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

#[cfg(test)]
impl TerminalLogic {
    pub(super) fn new(host: Box<dyn TerminalHost>) -> Self {
        Self {
            host,
            sessions: BTreeMap::new(),
        }
    }

    fn check_directory_budget(&self, directory: &str) -> Result<(), String> {
        let encoded = serde_json::to_string(directory)
            .map_err(|error| error.to_string())?
            .len();
        let existing = self.sessions.values().try_fold(0usize, |sum, session| {
            serde_json::to_string(&session.working_directory)
                .ok()
                .and_then(|value| sum.checked_add(value.len()))
        });
        if directory.is_empty()
            || encoded > 8 * 1024
            || existing
                .and_then(|value| value.checked_add(encoded))
                .is_none_or(|value| value > 32 * 1024)
        {
            return Err("terminal working directory limit exceeded".into());
        }
        Ok(())
    }

    fn owner(&self, id: &str, workspace: &str) -> Result<Option<String>, String> {
        match self.sessions.get(id) {
            Some(session) if session.attached && session.workspace == workspace => {
                Ok(session.owner.clone())
            }
            _ => Err("terminal session is not attached".into()),
        }
    }

    fn pty_id(&self, id: &str, workspace: &str) -> Result<String, String> {
        match self.sessions.get(id) {
            Some(session) if session.attached && session.workspace == workspace => {
                Ok(session.pty_id.clone())
            }
            _ => Err("terminal session is not attached".into()),
        }
    }

    fn require_owner(&self, id: &str, workspace: &str, caller: &str) -> Result<(), String> {
        if self
            .owner(id, workspace)?
            .is_some_and(|owner| owner != caller)
        {
            return Err("terminal is owned by another session".into());
        }
        Ok(())
    }

    fn touch(&mut self, id: &str) {
        if let Some(session) = self.sessions.get_mut(id) {
            session.last_activity = Instant::now();
        }
    }

    fn expire_owners(&mut self) {
        for session in self.sessions.values_mut() {
            if session.owner.is_some()
                && session.last_activity.elapsed() >= Duration::from_secs(300)
            {
                session.owner = None;
            }
        }
    }

    fn reap_closed(&mut self) {
        self.sessions
            .retain(|_, session| session.attached || self.host.forget(&session.pty_id).is_err());
    }

    /// Profile は Terminal 拡張が所有し、Host は既定の実行環境だけを提供する。
    fn profiles(&self) -> Result<v1::ProfilesResponse, String> {
        let info = self.host.information()?;
        let default_command = v1::ShellCommand {
            program: info.default_shell.program,
            arguments: info.default_shell.arguments,
            environment: Default::default(),
        };
        let make = |id: &str, name: &str, program: &str, arguments: &[&str]| v1::Profile {
            id: id.into(),
            name: name.into(),
            command: v1::ShellCommand {
                program: program.into(),
                arguments: arguments.iter().map(|value| (*value).into()).collect(),
                environment: Default::default(),
            },
        };
        let (default, mut profiles) = match info.pty {
            process_info::PtyKind::Conpty => (
                "powershell",
                vec![make("cmd", "Command Prompt", "cmd.exe", &["/D"])],
            ),
            process_info::PtyKind::Posix => (
                "login-shell",
                vec![
                    make("bash", "bash", "bash", &[]),
                    make("zsh", "zsh", "zsh", &[]),
                    make("fish", "fish", "fish", &[]),
                    make("pwsh", "PowerShell", "pwsh", &[]),
                ],
            ),
        };
        profiles.insert(
            0,
            v1::Profile {
                id: default.into(),
                name: if default == "powershell" {
                    "PowerShell"
                } else {
                    "Login Shell"
                }
                .into(),
                command: default_command,
            },
        );
        Ok(v1::ProfilesResponse {
            profiles,
            default: Some(default.into()),
        })
    }

    fn run(
        &mut self,
        operation: &str,
        payload: &str,
        caller: &str,
        workspace: &str,
    ) -> Result<Value, String> {
        self.reap_closed();
        self.expire_owners();
        match operation {
            "snowfairy.system.session-detached" | "snowfairy.system.release-claims" => {
                let _: serde_json::Value = decode(payload)?;
                for session in self.sessions.values_mut() {
                    if operation == "snowfairy.system.release-claims"
                        || session.owner.as_deref() == Some(caller)
                    {
                        session.owner = None;
                    }
                }
                Ok(Value::Null)
            }
            v1::INFO => {
                let _: v1::InfoRequest = decode(payload)?;
                let info = self.host.information()?;
                let pty = match info.pty {
                    process_info::PtyKind::Conpty => v1::PtyFlavor::Conpty,
                    process_info::PtyKind::Posix => v1::PtyFlavor::Posix,
                };
                encode(v1::InfoResponse {
                    pty,
                    default_shell: v1::ShellCommand {
                        program: info.default_shell.program,
                        arguments: info.default_shell.arguments,
                        environment: Default::default(),
                    },
                })
            }
            v1::PROFILES => {
                let _: v1::ProfilesRequest = decode(payload)?;
                encode(self.profiles()?)
            }
            v1::START_PROFILE => {
                let input: v1::StartProfileRequest = decode(payload)?;
                let profiles = self.profiles()?;
                let selected = input
                    .profile
                    .as_ref()
                    .or(profiles.default.as_ref())
                    .ok_or("no default terminal profile")?;
                let command = &profiles
                    .profiles
                    .iter()
                    .find(|profile| &profile.id == selected)
                    .ok_or("unknown terminal profile")?
                    .command;
                let start = v1::StartRequest {
                    requested_id: input.requested_id,
                    program: command.program.clone(),
                    arguments: command.arguments.clone(),
                    environment: command.environment.clone(),
                    working_directory: input.working_directory,
                    columns: input.columns,
                    rows: input.rows,
                };
                self.run(
                    v1::START,
                    &serde_json::to_string(&start).map_err(|error| error.to_string())?,
                    caller,
                    workspace,
                )
            }
            v1::LIST => {
                let _: ListRequest = decode(payload)?;
                let active = self
                    .sessions
                    .iter()
                    .filter(|(_, session)| session.attached && session.workspace == workspace)
                    .map(|(id, session)| SessionInfo {
                        id: id.clone(),
                        columns: session.columns,
                        rows: session.rows,
                        working_directory: session.working_directory.clone(),
                        owner: session.owner.clone(),
                    })
                    .collect::<Vec<_>>();
                encode(ListResponse { sessions: active })
            }
            v1::START => {
                let input: StartRequest = decode(payload)?;
                if let Some(id) = &input.requested_id {
                    let valid = id.strip_prefix("client-").is_some_and(|suffix| {
                        suffix.len() == 32
                            && suffix
                                .bytes()
                                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                    });
                    if !valid || self.sessions.contains_key(id) {
                        return Err("invalid or duplicate terminal session ID".into());
                    }
                }
                self.check_directory_budget(&input.working_directory)?;
                if input.columns == 0 || input.rows == 0 {
                    return Err("invalid terminal size".into());
                }
                let command = SpawnRequest {
                    program: input.program,
                    arguments: input.arguments,
                    environment: input
                        .environment
                        .into_iter()
                        .map(|(name, value)| EnvironmentEntry { name, value })
                        .collect(),
                    working_directory: input.working_directory.clone(),
                    initial_size: Size {
                        columns: input.columns,
                        rows: input.rows,
                    },
                };
                let pty = self.host.spawn(&command)?;
                self.host.attach(&pty)?;
                let id = input.requested_id.unwrap_or_else(|| pty.clone());
                self.sessions.insert(
                    id.clone(),
                    Session {
                        pty_id: pty,
                        attached: true,
                        columns: input.columns,
                        rows: input.rows,
                        working_directory: input.working_directory,
                        workspace: workspace.to_owned(),
                        owner: Some(caller.to_owned()),
                        last_activity: Instant::now(),
                    },
                );
                encode(StartResponse {
                    id,
                    owner: Some(caller.to_owned()),
                })
            }
            v1::WRITE => {
                let input: WriteRequest = decode(payload)?;
                self.require_owner(&input.id, workspace, caller)?;
                self.host
                    .write(&self.pty_id(&input.id, workspace)?, &input.bytes)?;
                self.touch(&input.id);
                Ok(Value::Null)
            }
            v1::RESIZE => {
                let input: ResizeRequest = decode(payload)?;
                self.require_owner(&input.id, workspace, caller)?;
                self.host.resize(
                    &self.pty_id(&input.id, workspace)?,
                    Size {
                        columns: input.columns,
                        rows: input.rows,
                    },
                )?;
                self.touch(&input.id);
                if let Some(session) = self.sessions.get_mut(&input.id) {
                    session.columns = input.columns;
                    session.rows = input.rows;
                }
                Ok(Value::Null)
            }
            v1::READ => {
                let input: ReadRequest = decode(payload)?;
                let current_owner = self.owner(&input.id, workspace)?;
                // JSON の byte 配列が dispatch 応答の上限を超えないよう制限する。
                if input.max_bytes == 0
                    || input.max_bytes > v1::MAX_READ_BYTES
                    || input.timeout_ms > v1::MAX_READ_WAIT_MS
                {
                    return Err("invalid terminal read limit".into());
                }
                let output = self.host.read(
                    &self.pty_id(&input.id, workspace)?,
                    input.offset,
                    input.max_bytes,
                    input.timeout_ms,
                )?;
                encode(ReadResponse {
                    bytes: output.bytes,
                    next: output.next,
                    lost_before: output.lost_before,
                    exit: output.exit.map(|exit| Exit { code: exit.code }),
                    read_error: output.read_error,
                    write_error: output.write_error,
                    owner: current_owner,
                })
            }
            v1::CLOSE => {
                let input: IdRequest = decode(payload)?;
                self.require_owner(&input.id, workspace, caller)?;
                let pty = self.pty_id(&input.id, workspace)?;
                self.host.kill(&pty)?;
                self.host.detach(&pty)?;
                if let Some(session) = self.sessions.get_mut(&input.id) {
                    session.attached = false;
                }
                self.reap_closed();
                Ok(Value::Null)
            }
            v1::ATTACH => {
                let input: IdRequest = decode(payload)?;
                encode(v1::OwnerResponse {
                    owner: self.owner(&input.id, workspace)?,
                })
            }
            v1::CLAIM | v1::RELEASE | v1::DETACH => {
                let input: IdRequest = decode(payload)?;
                let current = self.owner(&input.id, workspace)?;
                if operation == v1::RELEASE
                    && current.as_deref().is_some_and(|owner| owner != caller)
                {
                    return Err("terminal is owned by another session".into());
                }
                let next = if operation == v1::CLAIM {
                    Some(caller.to_owned())
                } else if current.as_deref() == Some(caller) {
                    None
                } else {
                    current
                };
                if let Some(session) = self.sessions.get_mut(&input.id) {
                    session.owner = next.clone();
                    session.last_activity = Instant::now();
                }
                encode(v1::OwnerResponse { owner: next })
            }
            _ => Err("unknown terminal operation".into()),
        }
    }

    /// 現在の拡張インスタンスに Host 能力のアダプターを設定する。
    pub(super) fn deactivate(&mut self) {
        for session in self.sessions.values().filter(|session| session.attached) {
            let _ = self.host.kill(&session.pty_id);
            let _ = self.host.detach(&session.pty_id);
        }
        self.sessions.clear();
    }

    pub(super) fn dispatch(
        &mut self,
        operation: &str,
        payload: &str,
        session: &str,
        workspace: &str,
    ) -> Result<String, String> {
        if session.is_empty() || workspace.is_empty() {
            return Err("missing authenticated context".into());
        }
        serde_json::to_string(&self.run(operation, payload, session, workspace)?)
            .map_err(|error| error.to_string())
    }
}
