use crate::BackendClient;
use crate::client::Client;
use client_api::{
    RequestBody, ResponseBody, WorkspaceOperation as Operation, WorkspaceOperationRequest,
    WorkspaceOperationResponse as Outcome, WorkspaceRelativePath,
};
use editor_core::{TaskId, WorkspaceId};
use git::{GitConnection, GitDiffSnapshot, GitError, GitErrorKind, GitSnapshot, WorktreeSnapshot};
use process::{ProcessConnection, ProcessError, ProcessErrorKind, ProcessRootId, ProcessSnapshot};
use task::{TaskConnection, TaskError};

pub(super) struct Connections {
    host: BackendClient,
    clients: std::sync::Mutex<std::collections::HashMap<client_api::WorkspaceId, Client>>,
}
impl Connections {
    pub(super) fn new(host: BackendClient) -> Self {
        Self {
            host,
            clients: Default::default(),
        }
    }
    pub(super) fn connect(&self, workspace: client_api::WorkspaceId) -> Result<Client, String> {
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
}

fn client(host: &Connections, workspace: &WorkspaceId) -> Result<Client, String> {
    let workspace =
        client_api::WorkspaceId::try_from(workspace).map_err(|error| error.to_string())?;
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
fn git_error(error: impl std::fmt::Display) -> GitError {
    GitError::new(GitErrorKind::Io, error.to_string())
}
fn relative(path: &str) -> Result<WorkspaceRelativePath, GitError> {
    WorkspaceRelativePath::parse(path).map_err(git_error)
}

pub(super) struct HostGit {
    host: Connections,
}
impl HostGit {
    pub fn new(host: BackendClient) -> Self {
        Self {
            host: Connections::new(host),
        }
    }
}
struct HostGitSubscription {
    _client: Client,
    receiver: backend_state::BackendEventReceiver,
    watermark: u64,
    initial: Option<Vec<git::GitRepositoryStatus>>,
}

impl git::GitSubscription for HostGitSubscription {
    fn recv_timeout(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<Option<git::GitUpdate>, GitError> {
        if let Some(initial) = self.initial.take() {
            return Ok(Some(git::GitUpdate::Snapshot(initial)));
        }
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let event = match self
                .receiver
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(event) => event,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Ok(None),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(git_error("Git subscription disconnected"));
                }
            };
            let sequence = event.event_sequence.value();
            if sequence <= self.watermark {
                continue;
            }
            if sequence != self.watermark.saturating_add(1) {
                return Err(git_error("Git event gap"));
            }
            self.watermark = sequence;
            match event.body {
                client_api::EventBody::GitStatusChanged { repository, .. } => {
                    return Ok(Some(git::GitUpdate::Changed(repository)));
                }
                client_api::EventBody::GitRepositoriesChanged { .. } => {
                    return Ok(Some(git::GitUpdate::RepositoriesChanged));
                }
                client_api::EventBody::GitWorktreesChanged { .. } => {
                    return Ok(Some(git::GitUpdate::WorktreesChanged));
                }
                client_api::EventBody::SnapshotRequired { .. } => {
                    return Err(git_error("Git snapshot required"));
                }
                _ => {}
            }
        }
    }
}

impl GitConnection for HostGit {
    fn subscribe(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Box<dyn git::GitSubscription>, GitError> {
        let id = client_api::WorkspaceId::try_from(workspace).map_err(git_error)?;
        let client = self
            .host
            .host
            .connect_workspace(id.clone())
            .map_err(git_error)?;
        let receiver = client.subscribe().map_err(git_error)?;
        let response = client
            .request(RequestBody::SnapshotResync(client_api::SnapshotRequest {
                workspace_id: id,
                reason: client_api::SnapshotReason::Reconnect,
            }))
            .map_err(git_error)?;
        let ResponseBody::SnapshotResync(response) = response else {
            return Err(git_error("Git snapshot unavailable"));
        };
        Ok(Box::new(HostGitSubscription {
            _client: client,
            receiver,
            watermark: response.snapshot.event_watermark.value(),
            initial: Some(response.snapshot.git_repositories),
        }))
    }
    fn repositories(
        &self,
        workspace: &WorkspaceId,
    ) -> Result<Vec<git::GitRepositorySnapshot>, GitError> {
        match execute(&self.host, workspace, Operation::GitRepositories).map_err(git_error)? {
            Outcome::GitRepositories(value) => Ok(value),
            _ => Err(git_error("Unexpected Git repositories")),
        }
    }
    fn repository_status(
        &self,
        workspace: &WorkspaceId,
        repository_id: &str,
    ) -> Result<GitSnapshot, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::RepositoryGitStatus {
                repository_id: repository_id.to_owned(),
            },
        )
        .map_err(git_error)?
        {
            Outcome::RepositoryGitStatus {
                repository_id: actual,
                status,
            } if actual == repository_id => Ok(status),
            _ => Err(git_error("Unexpected Git repository status")),
        }
    }
    fn repository_action(
        &self,
        workspace: &WorkspaceId,
        repository_id: &str,
        request: git::GitActionRequest,
    ) -> Result<git::GitActionResult, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::RepositoryGitAction {
                repository_id: repository_id.to_owned(),
                request,
            },
        )
        .map_err(git_error)?
        {
            Outcome::GitAction(result) => Ok(result),
            _ => Err(git_error("Unexpected Git repository operation")),
        }
    }

    fn open_worktree(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
    ) -> Result<std::path::PathBuf, GitError> {
        let id = client_api::WorkspaceId::try_from(workspace).map_err(git_error)?;
        self.host
            .host
            .open_worktree(id, worktree.clone())
            .map_err(git_error)
    }
    fn execute(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
        request: git::GitActionRequest,
    ) -> Result<git::GitActionResult, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::GitAction {
                worktree: worktree.cloned(),
                request,
            },
        )
        .map_err(git_error)?
        {
            Outcome::GitAction(result) => Ok(result),
            _ => Err(git_error("Unexpected Git result")),
        }
    }
    fn status(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
    ) -> Result<GitSnapshot, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::GitStatus {
                worktree: worktree.cloned(),
            },
        )
        .map_err(git_error)?
        {
            Outcome::GitStatus(value) => Ok(value),
            _ => Err(git_error("Unexpected Git status")),
        }
    }
    fn diff(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
        path: &str,
    ) -> Result<GitDiffSnapshot, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::GitDiff {
                path: relative(path)?,
                worktree: worktree.cloned(),
            },
        )
        .map_err(git_error)?
        {
            Outcome::GitDiff(value) => Ok(value),
            _ => Err(git_error("Unexpected Git diff")),
        }
    }
    fn worktrees(&self, workspace: &WorkspaceId) -> Result<Vec<WorktreeSnapshot>, GitError> {
        match execute(&self.host, workspace, Operation::Worktrees).map_err(git_error)? {
            Outcome::Worktrees(value) => Ok(value),
            _ => Err(git_error("Unexpected worktrees")),
        }
    }
    fn create_worktree(&self, workspace: &WorkspaceId) -> Result<WorktreeSnapshot, GitError> {
        match execute(&self.host, workspace, Operation::CreateWorktree).map_err(git_error)? {
            Outcome::Worktree(value) => Ok(value),
            _ => Err(git_error("Unexpected worktree")),
        }
    }
    fn import_file(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
        path: &str,
    ) -> Result<WorktreeSnapshot, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::ImportFile {
                worktree_id: worktree.clone(),
                path: relative(path)?,
            },
        )
        .map_err(git_error)?
        {
            Outcome::Worktree(value) => Ok(value),
            _ => Err(git_error("Unexpected worktree import")),
        }
    }
    fn discard_worktree(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
    ) -> Result<WorktreeSnapshot, GitError> {
        match execute(
            &self.host,
            workspace,
            Operation::DiscardWorktree {
                worktree_id: worktree.clone(),
            },
        )
        .map_err(git_error)?
        {
            Outcome::Worktree(value) => Ok(value),
            _ => Err(git_error("Unexpected worktree discard")),
        }
    }
}

/// Task ドメインは Host 側から削除済み (#443)。Client の Task UI が #444 で
/// 除かれるまで、既存の呼び出しを壊さずに未対応を返すための stub。
pub(super) struct UnsupportedTasks;

impl TaskConnection for UnsupportedTasks {
    fn load(&self, _: &WorkspaceId) -> Result<Vec<task::TaskSnapshot>, TaskError> {
        Err(TaskError::new("Task はこの Host では利用できません"))
    }
    fn start(&self, _: &WorkspaceId, _: task::TaskStart) -> Result<task::TaskSnapshot, TaskError> {
        Err(TaskError::new("Task はこの Host では利用できません"))
    }
    fn control(
        &self,
        _: &WorkspaceId,
        _: &editor_core::ExecutionId,
        _: &task::TaskControl,
    ) -> Result<(), TaskError> {
        Err(TaskError::new("Task はこの Host では利用できません"))
    }

    fn subscribe(&self, _: &WorkspaceId) -> Option<Box<dyn task::TaskSubscription>> {
        None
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
