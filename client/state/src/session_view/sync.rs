use std::sync::{Arc, Mutex};

use protocol_types::editor_core::WorkspaceId;
use protocol_types::workbench::{SessionViewConnection, WorkspaceView};

use super::{SessionViewSession, SessionViewWatch};

/// 現在の Workspace に対する購読 session を所有し、開き直しと公開を仲介する。
pub struct SessionViewSync {
    connection: Arc<dyn SessionViewConnection>,
    watch: SessionViewWatch,
    session: Mutex<Option<SessionViewSession>>,
}
impl SessionViewSync {
    pub fn new(connection: Arc<dyn SessionViewConnection>, watch: SessionViewWatch) -> Self {
        Self {
            connection,
            watch,
            session: Mutex::new(None),
        }
    }

    pub fn watch(&self) -> &SessionViewWatch {
        &self.watch
    }

    /// Workspace を開いたときに購読する。同じ Workspace なら何もしない。
    pub fn open(&self, workspace: &WorkspaceId) -> Result<(), String> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| "Workspace view の lock に失敗しました".to_owned())?;
        if session
            .as_ref()
            .is_some_and(|current| current.workspace() == workspace)
        {
            return Ok(());
        }
        if let Some(current) = session.take() {
            current.close();
        }
        *session = Some(SessionViewSession::start(
            self.connection.clone(),
            workspace.clone(),
            self.watch.clone(),
        )?);
        Ok(())
    }

    /// Workspace を閉じたときや終了時に購読を解除する。
    pub fn close(&self) {
        let Ok(mut session) = self.session.lock() else {
            return;
        };
        if let Some(current) = session.take() {
            current.close();
        }
    }

    pub fn publish(&self, view: WorkspaceView) -> Result<u64, String> {
        let session = self
            .session
            .lock()
            .map_err(|_| "Workspace view の lock に失敗しました".to_owned())?;
        session
            .as_ref()
            .ok_or_else(|| "Workspace view を購読していません".to_owned())?
            .publish(view)
    }

    pub fn resync(&self) -> Result<u64, String> {
        let session = self
            .session
            .lock()
            .map_err(|_| "Workspace view の lock に失敗しました".to_owned())?;
        session
            .as_ref()
            .ok_or_else(|| "Workspace view を購読していません".to_owned())?
            .resync()
    }
}
