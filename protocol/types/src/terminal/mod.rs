//! Terminal の値・wire DTO・`TerminalBackend` port の正本。
//!
//! Host と Client が共有する Terminal の状態・delta・入力・snapshot と、
//! backend への操作を定義する `TerminalBackend` port を持つ。

mod backend;
mod delta;
mod error;
mod input;
mod model;
mod pty_output;
mod screen;
#[cfg(test)]
mod tests;

pub use backend::TerminalBackend;
pub use delta::{TerminalDelta, TerminalRevision, TerminalRowUpdate, TerminalSnapshot};
pub use error::TerminalError;
pub use input::{TerminalEvent, TerminalInput, TerminalKey, TerminalKeyEvent, TerminalModifiers};
pub use model::{TerminalId, TerminalProfile, TerminalProfileId, TerminalProfiles, TerminalStatus};
pub use pty_output::{
    Exit, MAX_READ_BYTES, MAX_READ_WAIT_MS, PtyFlavor, ReadRequest, ReadResponse,
};
pub use screen::{
    MAX_SCROLLBACK_LINES, TerminalCell, TerminalColor, TerminalCursor, TerminalModes, TerminalRow,
    TerminalScreen, TerminalScrollbackDelta, TerminalSize,
};

/// Host が接続中の全 Client へ配信する Terminal の状態変化。
///
/// 出力は要求への応答ではなく、Workspace の event として全 Session へ流す。
/// 購読側は Workspace ID と Terminal ID で自分の表示と照合する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalOutput {
    pub workspace: String,
    pub terminal_id: TerminalId,
    pub event: TerminalEvent,
}
