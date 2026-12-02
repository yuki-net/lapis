use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::Ordering};

use terminal_state::{RestoredTerminal, TerminalSession};
use types::document::{DocumentConnection, DocumentError, DocumentErrorKind, DocumentRepository};
use types::editor_core::{DocumentId, WorkspaceId};
use types::settings::{SettingsError, SettingsRepository, SettingsScope};
use types::terminal::{
    TerminalBackend, TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalScreen,
    TerminalSize, TerminalSnapshot, TerminalStatus,
};
use types::workspace::{FileEntry, WorkspaceError};

use crate::*;

mod document_support;
mod support;
mod terminal_support;

use document_support::*;
use support::*;
use terminal_support::*;

#[path = "document_tests.rs"]
mod document_tests;
mod editor;
mod settings;
mod terminal;
