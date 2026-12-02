//! Terminal の値・wire DTO・`TerminalBackend` port の正本。
//!
//! Host と Client が共有する Terminal の状態・delta・入力・snapshot と、
//! backend への操作を定義する `TerminalBackend` port を持つ。

mod backend;
mod delta;
mod error;
mod input;
mod model;
mod screen;
#[cfg(test)]
mod tests;

pub use backend::TerminalBackend;
pub use delta::{TerminalDelta, TerminalRevision, TerminalRowUpdate, TerminalSnapshot};
pub use error::TerminalError;
pub use input::{TerminalEvent, TerminalInput, TerminalKey, TerminalKeyEvent, TerminalModifiers};
pub use model::{TerminalId, TerminalProfile, TerminalProfileId, TerminalProfiles, TerminalStatus};
pub use screen::{
    MAX_SCROLLBACK_LINES, TerminalCell, TerminalColor, TerminalCursor, TerminalModes, TerminalRow,
    TerminalScreen, TerminalScrollbackDelta, TerminalSize,
};
