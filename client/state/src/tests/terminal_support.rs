use std::path::Path;
use std::sync::Mutex;

use protocol_types::terminal::{
    TerminalBackend, TerminalDelta, TerminalError, TerminalEvent, TerminalId, TerminalInput,
    TerminalRow, TerminalRowUpdate, TerminalScreen, TerminalSize, TerminalSnapshot, TerminalStatus,
};

pub(crate) struct UnavailableTerminalBackend;

impl TerminalBackend for UnavailableTerminalBackend {
    fn start(&self, _cwd: &Path, _columns: u16, _rows: u16) -> Result<TerminalId, TerminalError> {
        Err(TerminalError::new("unavailable"))
    }

    fn input(&self, _id: &TerminalId, _input: &TerminalInput) -> Result<(), TerminalError> {
        Err(TerminalError::new("unavailable"))
    }

    fn resize(&self, _id: &TerminalId, _columns: u16, _rows: u16) -> Result<(), TerminalError> {
        Err(TerminalError::new("unavailable"))
    }

    fn drain(&self, _id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        Err(TerminalError::new("unavailable"))
    }

    fn terminate(&self, _id: &TerminalId) -> Result<(), TerminalError> {
        Err(TerminalError::new("unavailable"))
    }
}

pub(crate) struct ScriptedTerminalBackend {
    pub(crate) events: Mutex<Vec<TerminalEvent>>,
}

impl TerminalBackend for ScriptedTerminalBackend {
    fn start(&self, _cwd: &Path, _columns: u16, _rows: u16) -> Result<TerminalId, TerminalError> {
        Ok(TerminalId::new("scripted-terminal"))
    }

    fn input(&self, _id: &TerminalId, _input: &TerminalInput) -> Result<(), TerminalError> {
        Ok(())
    }

    fn resize(&self, _id: &TerminalId, _columns: u16, _rows: u16) -> Result<(), TerminalError> {
        Ok(())
    }

    fn drain(&self, _id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        Ok(self.events.lock().unwrap().drain(..).collect())
    }

    fn terminate(&self, _id: &TerminalId) -> Result<(), TerminalError> {
        Ok(())
    }
}

pub(crate) struct GapRecoveringTerminalBackend {
    pub(crate) events: Mutex<Vec<TerminalEvent>>,
    pub(crate) attach_count: Mutex<usize>,
}

impl TerminalBackend for GapRecoveringTerminalBackend {
    fn start(&self, _cwd: &Path, _columns: u16, _rows: u16) -> Result<TerminalId, TerminalError> {
        Ok(TerminalId::new("gap-terminal"))
    }

    fn input(&self, _id: &TerminalId, _input: &TerminalInput) -> Result<(), TerminalError> {
        Ok(())
    }

    fn resize(&self, _id: &TerminalId, _columns: u16, _rows: u16) -> Result<(), TerminalError> {
        Ok(())
    }

    fn drain(&self, _id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        Ok(self.events.lock().unwrap().drain(..).collect())
    }

    fn terminate(&self, _id: &TerminalId) -> Result<(), TerminalError> {
        Ok(())
    }

    fn attach(&self, cwd: &Path, id: &TerminalId) -> Result<TerminalSnapshot, TerminalError> {
        let mut count = self.attach_count.lock().unwrap();
        if *count == 0 {
            *count += 1;
            return Err(TerminalError::new("not attached yet"));
        }
        let mut screen = TerminalScreen::empty(TerminalSize::new(80, 24));
        screen.rows[0] = model_row(80, "resynced");
        Ok(TerminalSnapshot {
            id: id.clone(),
            cwd: cwd.to_owned(),
            status: TerminalStatus::Running,
            revision: 2,
            screen,
        })
    }
}

pub(crate) struct SelectiveAttachBackend;

impl TerminalBackend for SelectiveAttachBackend {
    fn start(&self, _cwd: &Path, _columns: u16, _rows: u16) -> Result<TerminalId, TerminalError> {
        panic!("refresh must never start a terminal")
    }

    fn input(&self, _id: &TerminalId, _input: &TerminalInput) -> Result<(), TerminalError> {
        unreachable!("refresh does not send terminal input")
    }

    fn resize(&self, _id: &TerminalId, _columns: u16, _rows: u16) -> Result<(), TerminalError> {
        unreachable!("refresh does not resize terminals")
    }

    fn drain(&self, id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        if id.as_str() == "recoverable" {
            Ok(vec![TerminalEvent::Delta(model_delta(
                1,
                TerminalSize::new(80, 24),
                "later terminal",
            ))])
        } else {
            Ok(Vec::new())
        }
    }

    fn terminate(&self, _id: &TerminalId) -> Result<(), TerminalError> {
        unreachable!("refresh does not terminate terminals")
    }

    fn attach(&self, cwd: &Path, id: &TerminalId) -> Result<TerminalSnapshot, TerminalError> {
        if id.as_str() == "unavailable" {
            return Err(TerminalError::new("terminal is still unavailable"));
        }
        Ok(TerminalSnapshot {
            id: id.clone(),
            cwd: cwd.to_owned(),
            status: TerminalStatus::Running,
            revision: 0,
            screen: TerminalScreen::empty(TerminalSize::new(80, 24)),
        })
    }
}

pub(crate) fn model_row(columns: u16, text: &str) -> TerminalRow {
    let mut row = TerminalRow::empty(columns);
    for (column, character) in text.chars().take(columns as usize).enumerate() {
        row.cells[column].text = character.to_string();
    }
    row
}

pub(crate) fn model_delta(revision: u64, size: TerminalSize, text: &str) -> TerminalDelta {
    TerminalDelta {
        revision,
        size,
        changed_rows: vec![TerminalRowUpdate {
            row: 0,
            value: model_row(size.columns, text),
        }],
        cursor: Default::default(),
        modes: Default::default(),
        scrollback: None,
    }
}
