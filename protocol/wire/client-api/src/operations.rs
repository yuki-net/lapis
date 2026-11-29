use crate::git::{GitDiffSnapshot, GitSnapshot, WorktreeSnapshot};
use crate::{WorkspaceId, WorkspaceRelativePath};
use editor_core::TaskId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Workspace 操作の要求。
pub struct WorkspaceOperationRequest {
    pub workspace_id: WorkspaceId,
    pub operation: WorkspaceOperation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
/// Workspace に対する Git 操作。
pub enum WorkspaceOperation {
    GitRepositories,
    RepositoryGitStatus {
        repository_id: String,
    },
    RepositoryGitAction {
        repository_id: String,
        request: crate::git::GitActionRequest,
    },
    GitAction {
        worktree: Option<TaskId>,
        request: crate::git::GitActionRequest,
    },
    GitStatus {
        worktree: Option<TaskId>,
    },
    GitDiff {
        path: WorkspaceRelativePath,
        worktree: Option<TaskId>,
    },
    Worktrees,
    CreateWorktree,
    ImportFile {
        worktree_id: TaskId,
        path: WorkspaceRelativePath,
    },
    DiscardWorktree {
        worktree_id: TaskId,
    },
    /// Host が所有するプロセスとその子孫。OS 全体の一覧は返さない。
    Processes,
    /// 所有する root とその子孫だけを終了する。
    TerminateProcess {
        root_id: process::ProcessRootId,
    },
}
impl WorkspaceOperation {
    pub const fn is_mutation(&self) -> bool {
        matches!(
            self,
            Self::GitAction { request, .. } | Self::RepositoryGitAction { request, .. } if request.action.is_mutation()
        ) || matches!(
            self,
            Self::CreateWorktree | Self::ImportFile { .. } | Self::DiscardWorktree { .. }
        )
    }
    pub const fn required_capability(&self) -> &'static str {
        match self {
            Self::GitAction { request, .. } | Self::RepositoryGitAction { request, .. } => {
                if request.action.is_mutation() {
                    "workspace.git.write"
                } else {
                    "workspace.git.read"
                }
            }
            Self::GitRepositories
            | Self::RepositoryGitStatus { .. }
            | Self::GitStatus { .. }
            | Self::GitDiff { .. }
            | Self::Worktrees => "workspace.git.read",
            Self::CreateWorktree | Self::ImportFile { .. } | Self::DiscardWorktree { .. } => {
                "workspace.git.write"
            }
            Self::Processes => "workspace.process.read",
            Self::TerminateProcess { .. } => "workspace.process.control",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", content = "value", rename_all = "snake_case")]
/// Workspace 操作の結果。
pub enum WorkspaceOperationResponse {
    GitRepositories(Vec<crate::git::GitRepositorySnapshot>),
    RepositoryGitStatus {
        repository_id: String,
        status: GitSnapshot,
    },
    GitAction(crate::git::GitActionResult),
    GitStatus(GitSnapshot),
    GitDiff(GitDiffSnapshot),
    Worktrees(Vec<WorktreeSnapshot>),
    Worktree(WorktreeSnapshot),
    Processes(process::ProcessSnapshot),
    Completed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{ChangeKind, GitFileSnapshot, WorktreeState};
    use crate::{RequestBody, RequestEnvelope, RequestId, ResponseBody, ResponseEnvelope};
    use editor_core::WorkspaceId as CoreWorkspaceId;
    use serde_json::Value;

    fn worktree() -> WorktreeSnapshot {
        WorktreeSnapshot {
            workspace_id: CoreWorkspaceId::new("workspace-1"),
            worktree_id: TaskId::new("task-1"),
            base_commit: "abc".into(),
            state: WorktreeState::Active,
            conflict: None,
        }
    }
    fn assert_no_internal_paths(value: &Value) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    assert!(!matches!(
                        key.as_str(),
                        "root" | "workspace_root" | "repository_root"
                    ));
                    assert_no_internal_paths(value);
                }
            }
            Value::Array(items) => {
                for item in items {
                    assert_no_internal_paths(item);
                }
            }
            _ => {}
        }
    }
    #[test]
    fn every_operation_round_trips_through_the_common_request_envelope() {
        let path = WorkspaceRelativePath::parse("note.txt").unwrap();
        let cases = vec![
            WorkspaceOperation::GitRepositories,
            WorkspaceOperation::RepositoryGitStatus {
                repository_id: "path:frontend".into(),
            },
            WorkspaceOperation::RepositoryGitAction {
                repository_id: "path:frontend".into(),
                request: crate::git::GitActionRequest {
                    action: crate::git::GitAction::History,
                    expected_head: None,
                },
            },
            WorkspaceOperation::GitStatus { worktree: None },
            WorkspaceOperation::GitStatus {
                worktree: Some(TaskId::new("task-1")),
            },
            WorkspaceOperation::GitDiff {
                path: path.clone(),
                worktree: None,
            },
            WorkspaceOperation::Worktrees,
            WorkspaceOperation::CreateWorktree,
            WorkspaceOperation::ImportFile {
                worktree_id: TaskId::new("task-1"),
                path,
            },
            WorkspaceOperation::DiscardWorktree {
                worktree_id: TaskId::new("task-1"),
            },
            WorkspaceOperation::Processes,
            WorkspaceOperation::TerminateProcess {
                root_id: process::ProcessRootId::try_new("process-1").unwrap(),
            },
        ];
        for operation in cases {
            let request = RequestEnvelope {
                request_id: RequestId::try_new("request-1").unwrap(),
                body: RequestBody::WorkspaceExecute(WorkspaceOperationRequest {
                    workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
                    operation,
                }),
            };
            let encoded = serde_json::to_value(&request).unwrap();
            assert_eq!(encoded["type"], "workspace.execute");
            assert_no_internal_paths(&encoded);
            assert_eq!(
                serde_json::from_value::<RequestEnvelope>(encoded).unwrap(),
                request
            );
        }
    }
    #[test]
    fn every_result_round_trips_without_internal_roots() {
        let cases = [
            WorkspaceOperationResponse::GitStatus(GitSnapshot {
                workspace_id: CoreWorkspaceId::new("workspace-1"),
                worktree_id: None,
                revision: 1,
                branch: "main".into(),
                head: "abc".into(),
                files: vec![GitFileSnapshot {
                    path: "note.txt".into(),
                    old_path: None,
                    kind: ChangeKind::Modified,
                    staged: false,
                }],
            }),
            WorkspaceOperationResponse::GitDiff(GitDiffSnapshot {
                path: "note.txt".into(),
                additions: 1,
                deletions: 0,
                patch: "+新規\n".into(),
                binary: false,
            }),
            WorkspaceOperationResponse::Worktrees(vec![worktree()]),
            WorkspaceOperationResponse::Worktree(worktree()),
            WorkspaceOperationResponse::Processes(process::ProcessSnapshot::default()),
            WorkspaceOperationResponse::Completed,
        ];
        for result in cases {
            let response = ResponseEnvelope {
                request_id: RequestId::try_new("request-1").unwrap(),
                body: ResponseBody::WorkspaceExecute(result),
            };
            let encoded = serde_json::to_value(&response).unwrap();
            assert_eq!(encoded["type"], "workspace.execute");
            assert_no_internal_paths(&encoded);
            assert_eq!(
                serde_json::from_value::<ResponseEnvelope>(encoded).unwrap(),
                response
            );
        }
    }
    #[test]
    fn process_operations_have_read_and_control_capabilities() {
        let terminate = WorkspaceOperation::TerminateProcess {
            root_id: process::ProcessRootId::try_new("process-1").unwrap(),
        };
        assert_eq!(
            WorkspaceOperation::Processes.required_capability(),
            "workspace.process.read"
        );
        assert_eq!(terminate.required_capability(), "workspace.process.control");
        assert!(!terminate.is_mutation());
    }
}
