use crate::BackendStateError;
use client_api::{WorkspaceOperation as Operation, WorkspaceOperationResponse as Outcome};
use editor_core::WorkspaceId;
use std::{path::Path, sync::Arc};

pub(crate) struct WorkspaceOperations {
    processes: Option<Arc<dyn process::ProcessRegistry>>,
    workspace_id: WorkspaceId,
}

impl WorkspaceOperations {
    pub fn new(
        processes: Option<Arc<dyn process::ProcessRegistry>>,
        workspace_id: &client_api::WorkspaceId,
    ) -> Self {
        Self {
            processes,
            workspace_id: WorkspaceId::new(workspace_id.as_str()),
        }
    }
    pub fn execute(
        &self,
        operation: Operation,
        _root: &Path,
    ) -> Result<Outcome, BackendStateError> {
        match operation {
            Operation::Processes => {
                let processes = self
                    .processes
                    .as_ref()
                    .ok_or(BackendStateError::Unsupported)?;
                Ok(Outcome::Processes(
                    processes.snapshot(Some(&self.workspace_id)),
                ))
            }
            Operation::TerminateProcess { root_id } => {
                let processes = self
                    .processes
                    .as_ref()
                    .ok_or(BackendStateError::Unsupported)?;
                processes
                    .terminate(Some(&self.workspace_id), &root_id)
                    .map_err(process_problem)?;
                Ok(Outcome::Completed)
            }
        }
    }
}

fn process_problem(error: process::ProcessError) -> BackendStateError {
    match error.kind() {
        // 所有外・不存在を区別せず、他 Workspace の root ID を探索させない。
        process::ProcessErrorKind::NotFound | process::ProcessErrorKind::NotOwned => {
            BackendStateError::WorkspaceDenied
        }
        process::ProcessErrorKind::Io => {
            BackendStateError::Operation("process operation failed".to_owned())
        }
    }
}
