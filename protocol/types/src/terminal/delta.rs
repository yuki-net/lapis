use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::model::{TerminalId, TerminalStatus};
use super::screen::{
    TerminalCursor, TerminalModes, TerminalRow, TerminalScreen, TerminalScrollbackDelta,
    TerminalSize,
};

pub type TerminalRevision = u64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalRowUpdate {
    pub row: u16,
    pub value: TerminalRow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalDelta {
    pub revision: TerminalRevision,
    pub size: TerminalSize,
    pub changed_rows: Vec<TerminalRowUpdate>,
    pub cursor: TerminalCursor,
    pub modes: TerminalModes,
    #[serde(default)]
    pub scrollback: Option<TerminalScrollbackDelta>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalSnapshot {
    pub id: TerminalId,
    pub cwd: PathBuf,
    pub status: TerminalStatus,
    pub revision: TerminalRevision,
    pub screen: TerminalScreen,
}

impl TerminalSnapshot {
    pub fn empty(id: TerminalId, cwd: PathBuf, status: TerminalStatus, size: TerminalSize) -> Self {
        Self {
            id,
            cwd,
            status,
            revision: 0,
            screen: TerminalScreen::empty(size),
        }
    }
}
