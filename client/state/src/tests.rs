use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, atomic::Ordering};

use client_terminal_state::{RestoredTerminal, TerminalSession};
use protocol_types::document::{
    DocumentConnection, DocumentError, DocumentErrorKind, DocumentRepository,
};
use protocol_types::editor_core::{DocumentId, WorkspaceId};
use protocol_types::settings::{SettingsError, SettingsRepository, SettingsScope};
use protocol_types::terminal::{
    TerminalBackend, TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalScreen,
    TerminalSize, TerminalSnapshot, TerminalStatus,
};
use protocol_types::workspace::{FileEntry, WorkspaceError};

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
