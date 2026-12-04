use protocol_terminal_renderer::normalized_size;
use protocol_types::terminal::{
    TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalSize,
};

use crate::session::sessions;

use super::TerminalService;

impl TerminalService {
    /// 文字入力を PTY へ送る。接続中の全 Session が入力できる。
    ///
    /// 最後に入力した Session へ画面サイズの優先権を移す。明示的な切り替え操作を
    /// 挟まず、今操作している画面の幅へ自然に追従させるため。
    pub fn input(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
        input: &TerminalInput,
    ) -> Result<(), TerminalError> {
        let taken = {
            let mut state = self.lock()?;
            let session = Self::session(&mut state, workspace, id)?;
            match input {
                // 文字列は 1 回の write にまとめる。PTY の入力キューは有限なので、
                // 1 文字ずつ書くと取りこぼすことがある。
                TerminalInput::Text(text) => self
                    .host
                    .write(id.as_str(), text.as_bytes())
                    .map_err(TerminalError::new)?,
                _ => session.engine.input(input)?,
            }
            let taken = session.owner.as_deref() != Some(caller);
            if taken {
                session.owner = Some(caller.to_owned());
            }
            taken
        };
        if taken {
            self.publish(
                workspace,
                id,
                TerminalEvent::Owner {
                    owner: Some(caller.to_owned()),
                },
            );
        }
        Ok(())
    }

    /// PTY の画面サイズを変える。優先権を持つ Session だけが行える。
    pub fn resize(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
        columns: u16,
        rows: u16,
    ) -> Result<(), TerminalError> {
        let delta = {
            let mut state = self.lock()?;
            let session = Self::session(&mut state, workspace, id)?;
            Self::require_owner(session, caller)?;
            let size = normalized_size(TerminalSize::new(columns, rows));
            self.host
                .resize(
                    id.as_str(),
                    sessions::Size {
                        columns: size.columns,
                        rows: size.rows,
                    },
                )
                .map_err(TerminalError::new)?;
            let delta = session.engine.resize(size);
            session.revision = delta.revision;
            delta
        };
        self.publish(workspace, id, TerminalEvent::Delta(delta));
        Ok(())
    }
}
