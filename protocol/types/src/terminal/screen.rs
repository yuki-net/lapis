use serde::{Deserialize, Serialize};

use super::delta::TerminalDelta;
use super::error::TerminalError;

pub const MAX_SCROLLBACK_LINES: usize = 2_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalSize {
    pub columns: u16,
    pub rows: u16,
}

impl TerminalSize {
    pub const fn new(columns: u16, rows: u16) -> Self {
        Self { columns, rows }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalColor {
    #[default]
    Default,
    Indexed(u8),
    Rgb {
        red: u8,
        green: u8,
        blue: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalCell {
    /// セルの主文字とcombining characterを連結したgrapheme。
    pub text: String,
    /// 端末上の占有幅。wide characterは2、spacerは0。
    pub width: u8,
    pub foreground: TerminalColor,
    pub background: TerminalColor,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
    pub inverse: bool,
}

impl Default for TerminalCell {
    fn default() -> Self {
        Self {
            text: " ".to_owned(),
            width: 1,
            foreground: TerminalColor::Default,
            background: TerminalColor::Default,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
            inverse: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalRow {
    pub cells: Vec<TerminalCell>,
    pub wrapped: bool,
}

impl TerminalRow {
    pub fn empty(columns: u16) -> Self {
        Self {
            cells: (0..columns).map(|_| TerminalCell::default()).collect(),
            wrapped: false,
        }
    }

    /// テスト用：指定したテキストで埋められた行を作成する。
    pub fn from_text(columns: u16, text: &str) -> Self {
        let mut row = Self::empty(columns);
        if !text.is_empty() {
            row.cells[0].text = text.to_owned();
        }
        row
    }

    pub fn plain_text(&self) -> String {
        self.cells
            .iter()
            .filter(|cell| cell.width != 0)
            .map(|cell| cell.text.as_str())
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalScrollbackDelta {
    pub reset: bool,
    pub dropped: u16,
    pub rows: Vec<TerminalRow>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalCursor {
    pub row: u16,
    pub column: u16,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalModes {
    pub application_cursor: bool,
    pub application_keypad: bool,
    pub bracketed_paste: bool,
    pub alternate_screen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalScreen {
    pub size: TerminalSize,
    pub rows: Vec<TerminalRow>,
    pub cursor: TerminalCursor,
    pub modes: TerminalModes,
    #[serde(default)]
    pub scrollback: Vec<TerminalRow>,
}

impl TerminalScreen {
    pub fn empty(size: TerminalSize) -> Self {
        Self {
            size,
            rows: (0..size.rows)
                .map(|_| TerminalRow::empty(size.columns))
                .collect(),
            cursor: TerminalCursor::default(),
            modes: TerminalModes::default(),
            scrollback: Vec::new(),
        }
    }

    pub fn plain_text(&self) -> String {
        self.rows
            .iter()
            .map(TerminalRow::plain_text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Deltaを適用して表示用のTerminal stateを更新する。
    /// atomic: validation失敗時は元のstateが完全に変更されない。
    pub fn apply_delta(&mut self, delta: &TerminalDelta) -> Result<(), TerminalError> {
        if delta.size.columns == 0
            || delta.size.rows == 0
            || delta.size.columns > 512
            || delta.size.rows > 256
        {
            return Err(TerminalError::new(format!(
                "invalid terminal size: {}x{}",
                delta.size.columns, delta.size.rows
            )));
        }

        // size変更時のvalidation
        let size_changed = self.size != delta.size;
        if size_changed {
            // rows validation
            for update in &delta.changed_rows {
                if update.row >= delta.size.rows
                    || update.value.cells.len() != delta.size.columns as usize
                {
                    return Err(TerminalError::new(format!(
                        "invalid terminal delta revision {}",
                        delta.revision
                    )));
                }
            }
        } else {
            // rows validation
            for update in &delta.changed_rows {
                if update.row >= self.size.rows
                    || update.value.cells.len() != self.size.columns as usize
                {
                    return Err(TerminalError::new(format!(
                        "invalid terminal delta revision {}",
                        delta.revision
                    )));
                }
            }
        }

        // scrollback validation
        if let Some(scrollback) = &delta.scrollback {
            let cols = if size_changed {
                delta.size.columns
            } else {
                self.size.columns
            };
            if scrollback
                .rows
                .iter()
                .any(|row| row.cells.len() != cols as usize)
            {
                return Err(TerminalError::new(format!(
                    "invalid terminal scrollback revision {}",
                    delta.revision
                )));
            }
            if !scrollback.reset {
                let dropped = usize::from(scrollback.dropped);
                if size_changed && dropped > 0 {
                    return Err(TerminalError::new(format!(
                        "terminal scrollback gap at revision {}",
                        delta.revision
                    )));
                }
                if !size_changed && dropped > self.scrollback.len() {
                    return Err(TerminalError::new(format!(
                        "terminal scrollback gap at revision {}",
                        delta.revision
                    )));
                }
                let base_len = if size_changed {
                    0
                } else {
                    self.scrollback.len()
                };
                let new_len = base_len.saturating_sub(dropped) + scrollback.rows.len();
                if new_len > MAX_SCROLLBACK_LINES {
                    return Err(TerminalError::new(format!(
                        "terminal scrollback is too large at revision {}",
                        delta.revision
                    )));
                }
            } else if scrollback.rows.len() > MAX_SCROLLBACK_LINES {
                return Err(TerminalError::new(format!(
                    "terminal scrollback is too large at revision {}",
                    delta.revision
                )));
            }
        }

        if size_changed {
            self.size = delta.size;
            self.rows = (0..delta.size.rows)
                .map(|_| TerminalRow::empty(delta.size.columns))
                .collect();
            self.scrollback.clear();
        }

        for update in &delta.changed_rows {
            self.rows[update.row as usize] = update.value.clone();
        }
        self.cursor = delta.cursor;
        self.modes = delta.modes;
        if let Some(scrollback) = &delta.scrollback {
            if scrollback.reset {
                self.scrollback = scrollback.rows.clone();
            } else {
                let dropped = usize::from(scrollback.dropped);
                self.scrollback.drain(..dropped);
                self.scrollback.extend(scrollback.rows.clone());
            }
        }
        Ok(())
    }
}
