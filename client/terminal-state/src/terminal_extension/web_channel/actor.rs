//! 端末ごとの actor。
//!
//! 入力や resize の要求はこのループから 1 本ずつ送る。出力は接続の event 購読から
//! `WebTerminalChannel::push` で届くため、ここでは取りに行かない。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use futures_channel::mpsc;
use futures_util::StreamExt;
use protocol_types::terminal::{TerminalId, TerminalProfileId, TerminalSize};
use protocol_wire::{
    TerminalRequest, TerminalResponse, WorkspaceId as ApiWorkspaceId, WorkspaceRelativePath,
};

use super::{
    State, WebChannelDriver, WebCommand, WebTerminalWire, display_snapshot, notify,
    validate_host_id, validate_size,
};

pub(super) struct Actor {
    state: Rc<RefCell<State>>,
    wire: Rc<dyn WebTerminalWire>,
    driver: WebChannelDriver,
    workspace_id: ApiWorkspaceId,
    display_root: PathBuf,
    id: TerminalId,
    cwd: Option<WorkspaceRelativePath>,
    host_id: Option<String>,
}

impl Actor {
    /// channel の state から接続周りの設定を引き継いで actor を作る。
    pub(super) fn new(
        state: &Rc<RefCell<State>>,
        id: TerminalId,
        cwd: Option<WorkspaceRelativePath>,
        host_id: Option<String>,
    ) -> Self {
        let borrowed = state.borrow();
        let config = &borrowed.config;
        Self {
            state: state.clone(),
            wire: config.wire.clone(),
            driver: config.driver.clone(),
            workspace_id: config.workspace_id.clone(),
            display_root: config.display_root.clone(),
            id,
            cwd,
            host_id,
        }
    }

    pub(super) fn spawn_start(
        self,
        size: TerminalSize,
        profile: Option<TerminalProfileId>,
        commands: mpsc::Receiver<WebCommand>,
    ) {
        let request = TerminalRequest::StartProfile {
            workspace_id: self.workspace_id.clone(),
            cwd: self.cwd.clone(),
            columns: size.columns,
            rows: size.rows,
            profile,
        };
        let driver = self.driver.clone();
        (driver.spawn)(Box::pin(async move {
            let host_id = match self.wire.request(request).await {
                Ok(TerminalResponse::Started { id }) => id,
                Ok(_) => {
                    self.fail("Terminal の開始応答が不正です".into());
                    return;
                }
                Err(error) => {
                    self.fail(error);
                    return;
                }
            };
            if let Err(error) = validate_host_id(host_id.as_str()) {
                self.fail(error);
                return;
            }
            self.attach_and_run(host_id.as_str().to_owned(), commands)
                .await;
        }));
    }

    pub(super) fn spawn_attach(self, commands: mpsc::Receiver<WebCommand>) {
        let Some(host_id) = self.host_id.clone() else {
            return;
        };
        let driver = self.driver.clone();
        (driver.spawn)(Box::pin(async move {
            self.attach_and_run(host_id, commands).await;
        }));
    }

    /// attach で snapshot を掴んでからコマンド待ちに入る。
    async fn attach_and_run(mut self, host_id: String, mut commands: mpsc::Receiver<WebCommand>) {
        let request = TerminalRequest::Attach {
            workspace_id: self.workspace_id.clone(),
            cwd: self.cwd.clone(),
            id: TerminalId::new(host_id.clone()),
        };
        match self.wire.request(request).await {
            Ok(TerminalResponse::Attached { snapshot }) => {
                if let Err(error) = validate_host_id(snapshot.id.as_str()) {
                    self.fail(error);
                    return;
                }
                let snapshot = display_snapshot(&self.display_root, snapshot);
                {
                    let mut state = self.state.borrow_mut();
                    if let Some(entry) = state.entries.get_mut(self.id.as_str()) {
                        entry.host_id = Some(host_id.clone());
                        if entry.projection.reset(snapshot) {
                            notify(&mut state);
                        }
                    }
                }
                self.host_id = Some(host_id);
                self.run(&mut commands).await;
            }
            Ok(_) => self.fail("Terminal の attach 応答が不正です".into()),
            Err(error) => self.fail(error),
        }
    }

    async fn run(&mut self, commands: &mut mpsc::Receiver<WebCommand>) {
        while let Some(command) = commands.next().await {
            if !self.wire.is_current() {
                return;
            }
            if !self.dispatch(command).await {
                return;
            }
        }
    }

    fn request(&self, operation: impl FnOnce(TerminalId) -> TerminalRequest) -> TerminalRequest {
        let host_id = self
            .host_id
            .clone()
            .unwrap_or_else(|| self.id.as_str().to_owned());
        operation(TerminalId::new(host_id))
    }

    /// 保留中のコマンドを wire へ送る。`false` なら actor を終了する。
    async fn dispatch(&mut self, command: WebCommand) -> bool {
        let request = match &command {
            WebCommand::Input(input) => self.request(|id| TerminalRequest::Input {
                workspace_id: self.workspace_id.clone(),
                id,
                input: input.clone(),
            }),
            WebCommand::Resize(size) => {
                if let Err(error) = validate_size(size) {
                    self.fail(error);
                    return false;
                }
                self.request(|id| TerminalRequest::Resize {
                    workspace_id: self.workspace_id.clone(),
                    id,
                    columns: size.columns,
                    rows: size.rows,
                })
            }
            WebCommand::Claim => self.request(|id| TerminalRequest::Claim {
                workspace_id: self.workspace_id.clone(),
                id,
            }),
            WebCommand::Release => self.request(|id| TerminalRequest::Release {
                workspace_id: self.workspace_id.clone(),
                id,
            }),
            WebCommand::Resync => {
                return self.resync().await;
            }
            WebCommand::Close => self.request(|id| TerminalRequest::Terminate {
                workspace_id: self.workspace_id.clone(),
                id,
            }),
        };
        match self.wire.request(request).await {
            Ok(TerminalResponse::Completed) => {}
            Ok(_) => {
                self.fail("Terminal の応答が不正です".into());
                return false;
            }
            Err(error) => {
                self.fail(error);
                return false;
            }
        }
        match command {
            WebCommand::Claim => self.set_owner(self.wire.caller_id()),
            WebCommand::Release => self.set_owner(None),
            WebCommand::Close => {
                let mut state = self.state.borrow_mut();
                if state.entries.remove(self.id.as_str()).is_some() {
                    notify(&mut state);
                }
                return false;
            }
            _ => {}
        }
        true
    }

    /// 差分の欠落を attach で修復する。`false` なら actor を終了する。
    async fn resync(&mut self) -> bool {
        let request = self.request(|id| TerminalRequest::Attach {
            workspace_id: self.workspace_id.clone(),
            cwd: self.cwd.clone(),
            id,
        });
        match self.wire.request(request).await {
            Ok(TerminalResponse::Attached { snapshot }) => {
                let snapshot = display_snapshot(&self.display_root, snapshot);
                let mut state = self.state.borrow_mut();
                if let Some(entry) = state.entries.get_mut(self.id.as_str())
                    && entry.projection.reset(snapshot)
                {
                    notify(&mut state);
                }
                true
            }
            Ok(_) => {
                self.fail("Terminal の attach 応答が不正です".into());
                false
            }
            Err(error) => {
                self.fail(error);
                false
            }
        }
    }

    fn fail(&self, error: String) {
        let mut state = self.state.borrow_mut();
        if let Some(entry) = state.entries.get_mut(self.id.as_str()) {
            entry.projection.fail(error);
            notify(&mut state);
        }
    }

    fn set_owner(&self, owner: Option<String>) {
        let mut state = self.state.borrow_mut();
        if let Some(entry) = state.entries.get_mut(self.id.as_str())
            && entry.projection.set_owner(owner)
        {
            notify(&mut state);
        }
    }
}
