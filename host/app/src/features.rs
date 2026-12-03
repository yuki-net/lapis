use crate::BackendClient;
use crate::client::Client;
use protocol_types::editor_core::WorkspaceId;
use protocol_types::process::{
    ProcessConnection, ProcessError, ProcessErrorKind, ProcessRootId, ProcessSnapshot,
};
use protocol_wire::{
    RequestBody, ResponseBody, SessionId, WorkspaceOperation as Operation,
    WorkspaceOperationRequest, WorkspaceOperationResponse as Outcome,
};

pub(super) struct Connections {
    host: BackendClient,
    clients: std::sync::Mutex<std::collections::HashMap<protocol_wire::WorkspaceId, Client>>,
}
impl Connections {
    pub(super) fn new(host: BackendClient) -> Self {
        Self {
            host,
            clients: Default::default(),
        }
    }
    pub(super) fn connect(&self, workspace: protocol_wire::WorkspaceId) -> Result<Client, String> {
        let mut clients = self
            .clients
            .lock()
            .map_err(|_| "Workspace接続を取得できません")?;
        if let Some(client) = clients.get(&workspace) {
            return Ok(client.clone());
        }
        let client = self
            .host
            .connect_workspace(workspace.clone())
            .map_err(|error| error.to_string())?;
        clients.insert(workspace, client.clone());
        Ok(client)
    }

    /// 接続済み Client の Session。リモート接続ではこの Session が操作権の caller になる。
    pub(super) fn session_id(&self) -> Option<SessionId> {
        self.clients.lock().ok()?.values().next()?.session_id()
    }
}

fn client(host: &Connections, workspace: &WorkspaceId) -> Result<Client, String> {
    let workspace =
        protocol_wire::WorkspaceId::try_from(workspace).map_err(|error| error.to_string())?;
    host.connect(workspace)
}
fn execute(
    host: &Connections,
    workspace: &WorkspaceId,
    operation: Operation,
) -> Result<Outcome, String> {
    let client = client(host, workspace)?;
    match client
        .request(RequestBody::WorkspaceExecute(WorkspaceOperationRequest {
            workspace_id: client.workspace_id().clone(),
            operation,
        }))
        .map_err(|error| error.to_string())?
    {
        ResponseBody::WorkspaceExecute(result) => Ok(result),
        ResponseBody::Error(error) => Err(error
            .detail
            .unwrap_or_else(|| error.code.as_str().to_owned())),
        _ => Err("Unexpected workspace response".to_owned()),
    }
}

pub(super) struct HostProcesses {
    host: Connections,
}

impl HostProcesses {
    pub fn new(host: BackendClient) -> Self {
        Self {
            host: Connections::new(host),
        }
    }
}

fn process_error(error: impl std::fmt::Display) -> ProcessError {
    ProcessError::new(ProcessErrorKind::Io, error.to_string())
}

impl ProcessConnection for HostProcesses {
    fn snapshot(&self, workspace: &WorkspaceId) -> Result<ProcessSnapshot, ProcessError> {
        match execute(&self.host, workspace, Operation::Processes).map_err(process_error)? {
            Outcome::Processes(snapshot) => Ok(snapshot),
            _ => Err(process_error("Unexpected process snapshot")),
        }
    }

    fn terminate(
        &self,
        workspace: &WorkspaceId,
        root_id: &ProcessRootId,
    ) -> Result<(), ProcessError> {
        match execute(
            &self.host,
            workspace,
            Operation::TerminateProcess {
                root_id: root_id.clone(),
            },
        )
        .map_err(process_error)?
        {
            Outcome::Completed => Ok(()),
            _ => Err(process_error("Unexpected process termination")),
        }
    }
}
