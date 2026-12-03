use protocol_terminal_renderer::normalized_size;
use protocol_types::terminal::{
    TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalSize,
};

use crate::session::sessions;

use super::{Live, MAX_DELTA_HISTORY, MAX_READ_BYTES, Reader, TerminalService};

impl TerminalService {
    pub fn input(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
        input: &TerminalInput,
    ) -> Result<(), TerminalError> {
        let mut state = self.lock()?;
        let session = Self::session(&mut state, workspace, id)?;
        Self::require_owner(session, caller)?;
        match input {
            // 文字列は 1 回の write にまとめる。PTY の入力キューは有限なので、
            // 1 文字ずつ書くと取りこぼすことがある。
            TerminalInput::Text(text) => self
                .host
                .write(id.as_str(), text.as_bytes())
                .map_err(TerminalError::new),
            _ => session.engine.input(input),
        }
    }

    pub fn resize(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
        columns: u16,
        rows: u16,
    ) -> Result<(), TerminalError> {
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
        session.history.push_back(delta);
        trim_history(session);
        Ok(())
    }

    /// 前回の `poll` 以降に起きた画面差分・終了・操作権の変化を返す。
    pub fn poll(
        &self,
        workspace: &str,
        caller: &str,
        id: &TerminalId,
    ) -> Result<Vec<TerminalEvent>, TerminalError> {
        let mut state = self.lock()?;
        self.reap(&mut state);
        let session = Self::session(&mut state, workspace, id)?;
        let output = self
            .host
            .read(id.as_str(), session.next, MAX_READ_BYTES, 0)
            .map_err(TerminalError::new)?;
        let lost = output.lost_before.is_some();
        if !output.bytes.is_empty() {
            let delta = session.engine.process(&output.bytes);
            session.revision = delta.revision;
            if !lost {
                session.history.push_back(delta);
                trim_history(session);
            }
        }
        session.next = output.next;
        if lost {
            session.history.clear();
            session.readers.clear();
        }
        if output.read_error.is_some() || output.write_error.is_some() {
            session.failed = true;
        }

        let previous = session.readers.get(caller);
        let revision = previous.map_or(0, |reader| reader.revision);
        let seen_owner = previous.and_then(|reader| reader.owner.clone());
        let stale = revision != session.revision
            && session
                .history
                .front()
                .is_some_and(|delta| delta.revision > revision.saturating_add(1));

        let mut events = Vec::new();
        if lost || stale {
            events.push(TerminalEvent::Snapshot(session.snapshot()));
        } else {
            events.extend(
                session
                    .history
                    .iter()
                    .filter(|delta| delta.revision > revision)
                    .cloned()
                    .map(TerminalEvent::Delta),
            );
        }
        let owner = session.owner.clone();
        if seen_owner.as_ref() != Some(&owner) {
            events.push(TerminalEvent::Owner {
                owner: owner.clone(),
            });
        }
        session.readers.insert(
            caller.to_owned(),
            Reader {
                revision: session.revision,
                owner: Some(owner),
            },
        );

        if let Some(exit) = output.exit
            && !session.exited
        {
            session.exited = true;
            events.push(TerminalEvent::Exited { code: exit.code });
        }
        if let Some(error) = output.read_error.or(output.write_error)
            && !session.failure_reported
        {
            session.failure_reported = true;
            events.push(TerminalEvent::Failed(error));
        }
        Ok(events)
    }
}

fn trim_history(session: &mut Live) {
    while session.history.len() > MAX_DELTA_HISTORY {
        session.history.pop_front();
    }
}
