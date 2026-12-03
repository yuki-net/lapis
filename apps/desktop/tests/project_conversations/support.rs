use client_state::WorkspaceDialog;
use host_app::BackendHost;
use std::{path::PathBuf, sync::Arc};

pub(super) struct NoDialog;

pub(super) fn terminal_test_host() -> (tempfile::TempDir, BackendHost) {
    let state = tempfile::tempdir().unwrap();
    let host = BackendHost::start_with_state_directory(state.path().to_owned()).unwrap();
    (state, host)
}

pub(super) fn terminal_test_backend(
    host: &BackendHost,
) -> Arc<dyn protocol_types::terminal::TerminalBackend> {
    let client: host_app::BackendClient = host.clone().into();
    client.terminals()
}

impl WorkspaceDialog for NoDialog {
    fn choose_workspace_path(&self) -> Option<PathBuf> {
        None
    }
    fn choose_save_path(&self, _: &str) -> Option<PathBuf> {
        None
    }
}
