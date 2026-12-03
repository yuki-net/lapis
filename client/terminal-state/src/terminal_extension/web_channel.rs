//! Web の認証済み接続を Terminal 専用 wire の薄い client として束ねる共有実装。
//!
//! wasm の adapter（client-state の `web_host::extension_terminal`）と test の
//! fake wire から使う。出力は接続の event 購読に `terminal.output` として届くため、
//! この module は受け取った変化を投影へ適用し、差分が飛んだときだけ actor が
//! `attach` で取り直す。

use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::Rc;

use futures_channel::mpsc;
use protocol_types::terminal::{
    TerminalEvent, TerminalId, TerminalInput, TerminalProfileId, TerminalProfiles, TerminalSize,
    TerminalSnapshot, TerminalStatus,
};
use protocol_wire::{
    TerminalRequest, TerminalResponse, WorkspaceId as ApiWorkspaceId, WorkspaceRelativePath,
};

use super::web_projection::Projection;

mod actor;

use actor::Actor;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Terminal 専用 wire への要求送信。wasm 実装は認証済み接続、test は fake。
pub trait WebTerminalWire {
    fn request(&self, request: TerminalRequest) -> BoxFuture<'_, Result<TerminalResponse, String>>;
    /// 接続自身の caller id。操作権 owner の判定に使う。
    fn caller_id(&self) -> Option<String>;
    /// 接続がまだ現在のものか。`false` なら actor は静かに終了する。
    fn is_current(&self) -> bool;
}

/// actor の起動と待機。wasm は `spawn_local` と gloo の timer、test は手動の executor。
#[derive(Clone)]
pub struct WebChannelDriver {
    pub spawn: Rc<dyn Fn(BoxFuture<'static, ()>)>,
    pub wait: Rc<dyn Fn(u32) -> BoxFuture<'static, ()>>,
}

pub struct WebChannelConfig {
    pub wire: Rc<dyn WebTerminalWire>,
    pub driver: WebChannelDriver,
    pub workspace_id: ApiWorkspaceId,
    /// wire の Workspace 相対 cwd を UI の仮想 root 配下の path へ戻す。
    pub display_root: PathBuf,
    /// Host が送った session 一覧の検査。不正なら discovery を更新しない。
    pub validate_sessions: fn(&[TerminalSnapshot]) -> Result<(), String>,
}

const MAX_TERMINALS: usize = 64;
const MAX_COLUMNS: u16 = 512;
const MAX_ROWS: u16 = 256;
const COMMAND_QUEUE: usize = 32;
const DISCOVERY_INTERVAL_MS: u32 = 2_000;

pub(super) enum WebCommand {
    Input(TerminalInput),
    Resize(TerminalSize),
    Claim,
    Release,
    Close,
    /// 差分が飛んだ画面を `attach` で取り直す。
    Resync,
}

pub(super) struct Entry {
    projection: Projection,
    commands: mpsc::Sender<WebCommand>,
    /// Host が払い出した ID。actor が開始・attach 後に設定する。
    pub(super) host_id: Option<String>,
}

pub(super) struct State {
    config: WebChannelConfig,
    entries: HashMap<String, Entry>,
    discovered: Vec<TerminalSnapshot>,
    profiles: Option<TerminalProfiles>,
    changes: Vec<mpsc::UnboundedSender<()>>,
    discovery_started: bool,
}

/// 現在の接続に紐づく Terminal channel。UI の同期 port から操作する。
pub struct WebTerminalChannel {
    state: Rc<RefCell<State>>,
}

pub(super) fn notify(state: &mut State) {
    state
        .changes
        .retain(|sender| sender.unbounded_send(()).is_ok());
}

pub(super) fn validate_size(size: &TerminalSize) -> Result<(), String> {
    if size.columns == 0 || size.rows == 0 || size.columns > MAX_COLUMNS || size.rows > MAX_ROWS {
        return Err("Terminal のサイズが不正です".into());
    }
    Ok(())
}

pub(super) fn validate_host_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 256 {
        return Err("Terminal session ID が不正です".into());
    }
    Ok(())
}

/// wire の Workspace 相対 cwd を UI の仮想 root 配下の path へ戻す。
fn display_path(root: &Path, cwd: Option<&WorkspaceRelativePath>) -> PathBuf {
    match cwd {
        Some(cwd) if !cwd.as_str().is_empty() && cwd.as_str() != "." => root.join(cwd.as_str()),
        _ => root.to_owned(),
    }
}

pub(super) fn display_snapshot(root: &Path, snapshot: TerminalSnapshot) -> TerminalSnapshot {
    let cwd = if snapshot.cwd.as_os_str().is_empty() {
        root.to_owned()
    } else {
        root.join(&snapshot.cwd)
    };
    TerminalSnapshot { cwd, ..snapshot }
}

impl WebTerminalChannel {
    pub fn new(config: WebChannelConfig) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                config,
                entries: HashMap::new(),
                discovered: Vec::new(),
                profiles: None,
                changes: Vec::new(),
                discovery_started: false,
            })),
        }
    }

    pub fn is_current(&self) -> bool {
        self.state.borrow().config.wire.is_current()
    }

    pub fn caller_id(&self) -> Option<String> {
        self.state.borrow().config.wire.caller_id()
    }

    /// profile と session 一覧の定期取得を始める。接続が無効になったら自動で止まる。
    pub fn start_discovery(&self) {
        let state = self.state.clone();
        let (wire, driver, workspace_id, display_root, validate_sessions) = {
            let mut borrowed = state.borrow_mut();
            if borrowed.discovery_started {
                return;
            }
            borrowed.discovery_started = true;
            let config = &borrowed.config;
            (
                config.wire.clone(),
                config.driver.clone(),
                config.workspace_id.clone(),
                config.display_root.clone(),
                config.validate_sessions,
            )
        };
        (driver.spawn)(Box::pin(async move {
            loop {
                if !wire.is_current() {
                    break;
                }
                if let Ok(TerminalResponse::Profiles { profiles }) = wire
                    .request(TerminalRequest::Profiles {
                        workspace_id: workspace_id.clone(),
                        cwd: None,
                    })
                    .await
                    && wire.is_current()
                {
                    let mut state = state.borrow_mut();
                    if state.profiles.as_ref() != Some(&profiles) {
                        state.profiles = Some(profiles);
                        notify(&mut state);
                    }
                }
                if let Ok(TerminalResponse::Sessions { sessions }) = wire
                    .request(TerminalRequest::List {
                        workspace_id: workspace_id.clone(),
                        cwd: None,
                    })
                    .await
                    && wire.is_current()
                    && validate_sessions(&sessions).is_ok()
                {
                    let active = state
                        .borrow()
                        .entries
                        .values()
                        .filter_map(|entry| entry.host_id.clone())
                        .collect::<Vec<_>>();
                    let found = sessions
                        .into_iter()
                        .filter(|session| {
                            !active.iter().any(|id| id.as_str() == session.id.as_str())
                        })
                        .map(|session| display_snapshot(&display_root, session))
                        .collect::<Vec<_>>();
                    let mut state = state.borrow_mut();
                    if state.discovered != found {
                        state.discovered = found;
                        notify(&mut state);
                    }
                }
                (driver.wait)(DISCOVERY_INTERVAL_MS).await;
            }
        }));
    }

    /// 新しい Terminal を開始する。`id` は client 側で発行したローカル ID。
    pub fn start(
        &self,
        id: TerminalId,
        cwd: Option<WorkspaceRelativePath>,
        size: TerminalSize,
        profile: Option<TerminalProfileId>,
    ) -> Result<TerminalSnapshot, String> {
        validate_size(&size)?;
        let (snapshot, commands) = {
            let mut state = self.state.borrow_mut();
            if let Some(entry) = state.entries.get(id.as_str()) {
                return Ok(entry.projection.snapshot.clone());
            }
            if state.entries.len() >= MAX_TERMINALS {
                return Err("Terminal の数が上限に達しました".into());
            }
            let display_cwd = display_path(&state.config.display_root, cwd.as_ref());
            let snapshot =
                TerminalSnapshot::empty(id.clone(), display_cwd, TerminalStatus::Running, size);
            let (commands, receiver) = mpsc::channel(COMMAND_QUEUE);
            state.entries.insert(
                id.as_str().into(),
                Entry {
                    projection: Projection::new(snapshot.clone()),
                    commands,
                    host_id: None,
                },
            );
            (snapshot, receiver)
        };
        self.actor(id, cwd, None)
            .spawn_start(size, profile, commands);
        Ok(snapshot)
    }

    /// 既存の Terminal へ attach する。entry があればその snapshot を返す。
    pub fn attach(
        &self,
        id: &TerminalId,
        cwd: Option<WorkspaceRelativePath>,
        size: TerminalSize,
    ) -> Result<TerminalSnapshot, String> {
        validate_size(&size)?;
        let (snapshot, commands) = {
            let mut state = self.state.borrow_mut();
            if let Some(entry) = state.entries.get(id.as_str()) {
                return Ok(entry.projection.snapshot.clone());
            }
            if state.entries.len() >= MAX_TERMINALS {
                return Err("Terminal の数が上限に達しました".into());
            }
            let display_cwd = display_path(&state.config.display_root, cwd.as_ref());
            let snapshot =
                TerminalSnapshot::empty(id.clone(), display_cwd, TerminalStatus::Running, size);
            let (commands, receiver) = mpsc::channel(COMMAND_QUEUE);
            state.entries.insert(
                id.as_str().into(),
                Entry {
                    projection: Projection::new(snapshot.clone()),
                    commands,
                    host_id: Some(id.as_str().to_owned()),
                },
            );
            (snapshot, receiver)
        };
        self.actor(id.clone(), cwd, Some(id.as_str().to_owned()))
            .spawn_attach(commands);
        Ok(snapshot)
    }

    pub fn input(&self, id: &TerminalId, input: &TerminalInput) -> Result<(), String> {
        self.send(id, WebCommand::Input(input.clone()))
    }

    pub fn resize(&self, id: &TerminalId, size: TerminalSize) -> Result<(), String> {
        self.send(id, WebCommand::Resize(size))
    }

    pub fn claim(&self, id: &TerminalId) -> Result<(), String> {
        self.send(id, WebCommand::Claim)
    }

    pub fn release(&self, id: &TerminalId) -> Result<(), String> {
        self.send(id, WebCommand::Release)
    }

    pub fn terminate(&self, id: &TerminalId) -> Result<(), String> {
        self.send(id, WebCommand::Close)
    }

    fn send(&self, id: &TerminalId, command: WebCommand) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        let entry = state
            .entries
            .get_mut(id.as_str())
            .ok_or("Terminal がありません")?;
        if entry.projection.finished {
            return Err("Terminal は終了しています".into());
        }
        entry
            .commands
            .try_send(command)
            .map_err(|_| "Terminal の送信待ちが一杯です".to_owned())
    }

    /// 接続の event 購読が届けた状態変化を投影へ適用する。
    ///
    /// 差分が飛んでいた場合は actor に `attach` での取り直しを要求する。
    pub fn push(&self, terminal_id: &str, event: TerminalEvent) {
        let mut state = self.state.borrow_mut();
        let Some(entry) = state
            .entries
            .values_mut()
            .find(|entry| entry.host_id.as_deref() == Some(terminal_id))
        else {
            return;
        };
        let (changed, resync) = match entry.projection.apply_events(vec![event]) {
            Ok(applied) => (applied.changed, !applied.contiguous),
            Err(error) => {
                entry.projection.fail(error);
                (true, false)
            }
        };
        if resync {
            let _ = entry.commands.try_send(WebCommand::Resync);
        }
        if changed {
            notify(&mut state);
        }
    }

    /// actor が積んだイベントを取り出す。終了した terminal は entry も消す。
    pub fn drain(&self, id: &TerminalId) -> Result<Vec<TerminalEvent>, String> {
        let mut state = self.state.borrow_mut();
        let (events, finished) = {
            let entry = state
                .entries
                .get_mut(id.as_str())
                .ok_or("Terminal がありません")?;
            (
                std::mem::take(&mut entry.projection.events),
                entry.projection.finished,
            )
        };
        if finished {
            state.entries.remove(id.as_str());
        }
        Ok(events)
    }

    pub fn profiles(&self) -> Option<TerminalProfiles> {
        self.state.borrow().profiles.clone()
    }

    pub fn discovered(&self) -> Vec<TerminalSnapshot> {
        self.state.borrow().discovered.clone()
    }

    pub fn changes(&self) -> Option<mpsc::UnboundedReceiver<()>> {
        let (sender, receiver) = mpsc::unbounded();
        self.state.borrow_mut().changes.push(sender);
        Some(receiver)
    }

    fn actor(
        &self,
        id: TerminalId,
        cwd: Option<WorkspaceRelativePath>,
        host_id: Option<String>,
    ) -> Actor {
        Actor::new(&self.state, id, cwd, host_id)
    }
}

#[cfg(test)]
mod tests;
