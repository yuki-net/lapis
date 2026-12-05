//! PTY の読み取りスレッド。セッションが消えるまで読み続け、差分を配信経路へ渡す。

use std::{
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex},
};

use crate::session::{TerminalHost, sessions};
use protocol_types::terminal::{TerminalError, TerminalEvent, TerminalId, TerminalOutput};

use super::{MAX_READ_BYTES, OutputSink, READ_WAIT_MS, State};

/// セッションが消えるまで PTY を読み続け、画面差分を sink へ渡す。
pub(super) fn read_loop(
    host: &(dyn TerminalHost + Send + Sync),
    state: &Mutex<State>,
    sink: &OutputSink,
    id: &TerminalId,
) {
    loop {
        let Some((workspace, next)) = read_position(state, id) else {
            return;
        };
        let output = match host.read(id.as_str(), next, MAX_READ_BYTES, READ_WAIT_MS) {
            Ok(output) => output,
            Err(error) => {
                for event in fail(state, id, error) {
                    sink(TerminalOutput {
                        workspace: workspace.clone(),
                        terminal_id: id.clone(),
                        event,
                    });
                }
                return;
            }
        };
        let (events, finished) = apply_output(state, id, &output);
        for event in events {
            sink(TerminalOutput {
                workspace: workspace.clone(),
                terminal_id: id.clone(),
                event,
            });
        }
        if finished {
            return;
        }
    }
}

/// 次に読む位置。セッションが消えていれば `None`。
pub(super) fn read_position(state: &Mutex<State>, id: &TerminalId) -> Option<(String, u64)> {
    let state = state.lock().ok()?;
    state
        .sessions
        .get(id.as_str())
        .map(|session| (session.workspace.clone(), session.next))
}

/// 読み取った出力を画面モデルへ適用し、配信する event と読み取りの終了を返す。
pub(super) fn apply_output(
    state: &Mutex<State>,
    id: &TerminalId,
    output: &sessions::Output,
) -> (Vec<TerminalEvent>, bool) {
    let Ok(mut state) = state.lock() else {
        return (Vec::new(), true);
    };
    let Some(session) = state.sessions.get_mut(id.as_str()) else {
        return (Vec::new(), true);
    };
    let mut events = Vec::new();
    if !output.bytes.is_empty() {
        let delta = session.engine.process(&output.bytes);
        session.revision = delta.revision;
        events.push(if output.lost_before.is_some() {
            // 読み取り位置が飛んだ出力は差分として配れない。全画面を送り直す。
            TerminalEvent::Snapshot(session.pushed_snapshot())
        } else {
            TerminalEvent::Delta(delta)
        });
    }
    session.next = output.next;
    if output.read_error.is_some() || output.write_error.is_some() {
        session.failed = true;
    }
    if let Some(exit) = &output.exit
        && !session.exited
    {
        session.exited = true;
        events.push(TerminalEvent::Exited { code: exit.code });
    }
    if let Some(error) = output
        .read_error
        .clone()
        .or_else(|| output.write_error.clone())
        && !session.failure_reported
    {
        session.failure_reported = true;
        events.push(TerminalEvent::Failed(error));
    }
    (events, session.exited)
}

/// 読み取り自体に失敗したセッションを失敗として 1 度だけ通知する。
pub(super) fn fail(state: &Mutex<State>, id: &TerminalId, error: String) -> Vec<TerminalEvent> {
    let Ok(mut state) = state.lock() else {
        return Vec::new();
    };
    let Some(session) = state.sessions.get_mut(id.as_str()) else {
        return Vec::new();
    };
    if session.failure_reported {
        return Vec::new();
    }
    session.failure_reported = true;
    session.failed = true;
    vec![TerminalEvent::Failed(error)]
}

pub(super) struct HostWriter {
    pub(super) host: Arc<dyn TerminalHost + Send + Sync>,
    pub(super) id: String,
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

pub(super) fn path_string(path: &Path) -> Result<String, TerminalError> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| TerminalError::new("Terminal working directory is not UTF-8"))
}
