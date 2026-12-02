use serde::{Deserialize, Serialize};

use super::delta::{TerminalDelta, TerminalSnapshot};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalKey {
    Character(String),
    Enter,
    Backspace,
    Tab,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    Function(u8),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalKeyEvent {
    pub key: TerminalKey,
    pub modifiers: TerminalModifiers,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum TerminalInput {
    Text(String),
    Key(TerminalKeyEvent),
    Paste(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerminalEvent {
    Delta(TerminalDelta),
    Snapshot(TerminalSnapshot),
    /// 入力できる Session。`None` は誰も操作していない。
    Owner {
        owner: Option<String>,
    },
    Exited {
        code: Option<i32>,
    },
    Failed(String),
}
