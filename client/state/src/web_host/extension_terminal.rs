//! Web の認証済み接続に紐づく Terminal 接続の薄い wire adapter。
//!
//! 接続の解決と仮想 root の path 変換だけをここが持ち、実体（端末ごとの actor と
//! 画面投影）は `client_terminal_state::terminal_extension::web_channel` が持つ。

use std::{cell::RefCell, path::Path, path::PathBuf, rc::Rc};

use client_core::browser::BrowserConnection;
use client_terminal_state::terminal_extension::web_channel::{
    BoxFuture, WebChannelConfig, WebChannelDriver, WebTerminalChannel, WebTerminalWire,
};
use futures_channel::mpsc;
use protocol_types::editor_core::WorkspaceId;
use protocol_types::terminal::{
    TerminalBackend, TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalProfileId,
    TerminalProfiles, TerminalSize, TerminalSnapshot,
};
use protocol_wire::{
    RequestBody, ResponseBody, TerminalRequest, TerminalResponse,
    WorkspaceRelativePath as ApiWorkspaceRelativePath,
};

use super::{BACKEND, SWITCHING};
use crate::web_switch::terminal_relative_cwd;

thread_local! {
    /// 現在の接続・Workspace に紐づく channel。接続が変われば作り直す。
    static CHANNEL: RefCell<Option<Rc<WebTerminalChannel>>> = const { RefCell::new(None) };
}

/// 既存 UI の同期 port を Web の非同期 Terminal wire へ接続する。
#[derive(Clone, Copy)]
pub struct ExtensionTerminalBackend;

/// 認証済み接続を Terminal 専用 wire として束ねる。
struct ConnectionWire {
    connection: Rc<BrowserConnection>,
    workspace: WorkspaceId,
}

impl WebTerminalWire for ConnectionWire {
    fn request(&self, request: TerminalRequest) -> BoxFuture<'_, Result<TerminalResponse, String>> {
        let connection = self.connection.clone();
        let workspace = self.workspace.clone();
        Box::pin(async move {
            ensure_current(&connection, &workspace)?;
            let response = super::request(&connection, RequestBody::Terminal(request)).await?;
            ensure_current(&connection, &workspace)?;
            let ResponseBody::Terminal(response) = response else {
                return Err("Terminal の応答が不正です".into());
            };
            Ok(response)
        })
    }

    fn caller_id(&self) -> Option<String> {
        // 操作権の owner は Host 側でこの接続の Session ID になる。
        self.connection
            .session_id()
            .map(|session| session.as_str().to_owned())
    }

    fn is_current(&self) -> bool {
        ensure_current(&self.connection, &self.workspace).is_ok()
    }
}

fn connected() -> Result<(Rc<BrowserConnection>, WorkspaceId), String> {
    if SWITCHING.with(|switching| switching.get()) {
        return Err("Workspace切替中です".into());
    }
    BACKEND
        .with(|backend| {
            let backend = backend.borrow();
            let state = backend.as_ref().ok_or("Host に接続していません")?;
            if !state.extensions_connected {
                return Err("Host に接続していません");
            }
            Ok((state.connection.clone(), state.workspace.clone()))
        })
        .map_err(str::to_owned)
}

fn ensure_current(
    connection: &Rc<BrowserConnection>,
    workspace: &WorkspaceId,
) -> Result<(), String> {
    let (current, current_workspace) = connected()?;
    if !Rc::ptr_eq(connection, &current) || workspace != &current_workspace {
        return Err("Host または Workspace が変更されました".into());
    }
    Ok(())
}

/// 現在の接続・Workspace に紐づく channel を返す。接続が変わっていたら作り直す。
fn channel() -> Result<Rc<WebTerminalChannel>, TerminalError> {
    let (connection, workspace) = connected().map_err(TerminalError::new)?;
    CHANNEL.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(existing) = slot.as_ref()
            && existing.is_current()
        {
            return Ok(existing.clone());
        }
        let api_workspace = super::api_workspace(&workspace);
        let channel = Rc::new(WebTerminalChannel::new(WebChannelConfig {
            wire: Rc::new(ConnectionWire {
                connection,
                workspace,
            }),
            driver: WebChannelDriver {
                spawn: Rc::new(|future| wasm_bindgen_futures::spawn_local(future)),
                wait: Rc::new(|millis| {
                    Box::pin(async move {
                        gloo_timers::future::TimeoutFuture::new(millis).await;
                    })
                }),
            },
            workspace_id: api_workspace,
            display_root: PathBuf::from(super::ROOT),
            validate_sessions: crate::web_switch::validate_terminal_sessions,
        }));
        channel.start_discovery();
        *slot = Some(channel.clone());
        Ok(channel)
    })
}

/// 接続の event 購読が届けた Terminal の状態変化を、端末ごとの投影へ渡す。
///
/// 認証済み接続に 1 本だけある channel へ配るため、接続が変わった後の遅れた
/// 通知は宛先が見つからずに捨てられる。
pub fn terminal_output(terminal_id: &protocol_wire::TerminalId, event: TerminalEvent) {
    CHANNEL.with(|slot| {
        if let Some(channel) = slot.borrow().as_ref() {
            channel.push(terminal_id.as_str(), event);
        }
    });
}

/// UI の仮想 root 配下の path を、専用 wire の Workspace 相対 path へ変換する。
fn parse_cwd(value: &str) -> Result<Option<ApiWorkspaceRelativePath>, String> {
    if value == "." || value.is_empty() {
        return Ok(None);
    }
    ApiWorkspaceRelativePath::parse(value)
        .map(Some)
        .map_err(|_| "Terminal の作業パスが不正です".into())
}

fn relative_cwd(cwd: &Path) -> Result<Option<ApiWorkspaceRelativePath>, TerminalError> {
    parse_cwd(&terminal_relative_cwd(cwd).map_err(TerminalError::new)?).map_err(TerminalError::new)
}

fn random_id() -> Result<TerminalId, TerminalError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| TerminalError::new(error.to_string()))?;
    Ok(TerminalId::new(format!(
        "client-{}",
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )))
}

impl TerminalBackend for ExtensionTerminalBackend {
    fn start(&self, cwd: &Path, columns: u16, rows: u16) -> Result<TerminalId, TerminalError> {
        self.start_profile(cwd, columns, rows, None)
    }

    fn start_profile(
        &self,
        cwd: &Path,
        columns: u16,
        rows: u16,
        profile: Option<&TerminalProfileId>,
    ) -> Result<TerminalId, TerminalError> {
        let channel = channel()?;
        let id = random_id()?;
        channel
            .start(
                id.clone(),
                relative_cwd(cwd)?,
                TerminalSize::new(columns, rows),
                profile.map(|profile| TerminalProfileId::new(profile.as_str())),
            )
            .map_err(TerminalError::new)?;
        Ok(id)
    }

    fn profiles(&self, cwd: &Path) -> Result<TerminalProfiles, TerminalError> {
        terminal_relative_cwd(cwd).map_err(TerminalError::new)?;
        channel()?
            .profiles()
            .ok_or_else(|| TerminalError::new("Terminal profile の取得中です"))
    }

    fn list(&self, _cwd: &Path) -> Result<Vec<TerminalSnapshot>, TerminalError> {
        Ok(channel()?.discovered())
    }

    fn attach(&self, cwd: &Path, id: &TerminalId) -> Result<TerminalSnapshot, TerminalError> {
        let channel = channel()?;
        let size = channel
            .discovered()
            .iter()
            .find(|item| item.id == *id)
            .map(|item| item.screen.size)
            .unwrap_or(TerminalSize::new(80, 24));
        channel
            .attach(id, relative_cwd(cwd)?, size)
            .map_err(TerminalError::new)
    }

    fn input(&self, id: &TerminalId, input: &TerminalInput) -> Result<(), TerminalError> {
        channel()?.input(id, input).map_err(TerminalError::new)
    }

    fn resize(&self, id: &TerminalId, columns: u16, rows: u16) -> Result<(), TerminalError> {
        channel()?
            .resize(id, TerminalSize::new(columns, rows))
            .map_err(TerminalError::new)
    }

    fn caller_id(&self) -> Option<String> {
        channel().ok()?.caller_id()
    }

    fn claim(&self, id: &TerminalId) -> Result<(), TerminalError> {
        channel()?.claim(id).map_err(TerminalError::new)
    }

    fn release(&self, id: &TerminalId) -> Result<(), TerminalError> {
        channel()?.release(id).map_err(TerminalError::new)
    }

    fn terminate(&self, id: &TerminalId) -> Result<(), TerminalError> {
        channel()?.terminate(id).map_err(TerminalError::new)
    }

    fn drain(&self, id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        channel()?.drain(id).map_err(TerminalError::new)
    }

    fn changes(&self) -> Option<mpsc::UnboundedReceiver<()>> {
        channel().ok()?.changes()
    }
}
