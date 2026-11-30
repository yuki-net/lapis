//! Workspace が保持する Git の状態更新と、git 拡張イベントの再配信 (#446 part 2)。
//!
//! status の重複排除と worktree の削除追跡は従来どおり Host が持つが、
//! 状態の発生源は git 拡張が発行する `extension.event` に変わった。
//! git 拡張の topic は既存の `git.*` event body へ翻訳して購読 Session へ配信する。

use super::*;

/// git 拡張が発行する extension.event の topic 名。
pub(crate) const GIT_STATUS_CHANGED_TOPIC: &str = "git.status_changed";
pub(crate) const GIT_REPOSITORIES_CHANGED_TOPIC: &str = "git.repositories_changed";
pub(crate) const GIT_WORKTREES_CHANGED_TOPIC: &str = "git.worktrees_changed";

/// Workspace ごとの Git 状態。status の重複排除と worktree の削除追跡を所有する。
#[derive(Default)]
pub(crate) struct GitState {
    statuses: HashMap<String, client_api::git::GitRepositoryStatus>,
    removed_worktrees: HashSet<String>,
    repositories: Option<HashSet<String>>,
}

impl GitState {
    pub(crate) fn statuses(&self) -> impl Iterator<Item = &client_api::git::GitRepositoryStatus> {
        self.statuses.values()
    }

    /// 新しい revision の status だけを受け入れ、受理した status を返す。
    fn accept(
        &mut self,
        repository_id: String,
        status: client_api::git::GitSnapshot,
    ) -> Option<client_api::git::GitRepositoryStatus> {
        if self.removed_worktrees.contains(&repository_id) {
            return None;
        }
        if !repository_id.starts_with("worktree:")
            && self
                .repositories
                .as_ref()
                .is_some_and(|known| !known.contains(&repository_id))
        {
            return None;
        }
        if self
            .statuses
            .get(&repository_id)
            .is_some_and(|current| current.status.revision >= status.revision)
        {
            return None;
        }
        let repository = client_api::git::GitRepositoryStatus {
            repository_id: repository_id.clone(),
            status,
        };
        self.statuses.insert(repository_id, repository.clone());
        Some(repository)
    }

    /// 削除された worktree の status を破棄し、それ以外の状態を追跡する。
    fn apply_worktree(&mut self, tree: &client_api::git::WorktreeSnapshot) {
        let id = format!("worktree:{}", tree.worktree_id.as_str());
        if tree.state == client_api::git::WorktreeState::Discarded {
            self.statuses.remove(&id);
            self.removed_worktrees.insert(id);
        } else {
            self.removed_worktrees.remove(&id);
        }
    }

    /// repository 一覧を反映し、一覧が変化したかを返す。
    fn apply_repositories(
        &mut self,
        repositories: &[client_api::git::GitRepositorySnapshot],
    ) -> bool {
        let known: HashSet<String> = repositories
            .iter()
            .map(|repository| repository.id.clone())
            .collect();
        let list_changed = self
            .repositories
            .as_ref()
            .is_some_and(|previous| previous != &known);
        self.statuses
            .retain(|id, _| id.starts_with("worktree:") || known.contains(id));
        self.repositories = Some(known);
        list_changed
    }
}

/// repositories_changed の payload。拡張が発行した repository 一覧。
#[derive(serde::Deserialize)]
struct RepositoriesChangedPayload {
    repositories: Vec<client_api::git::GitRepositorySnapshot>,
}

/// worktrees_changed の payload。拡張が発行した worktree の状態。
#[derive(serde::Deserialize)]
struct WorktreesChangedPayload {
    worktree: client_api::git::WorktreeSnapshot,
}

/// repository id がこの Workspace の wire 表現として正しいか。
/// 絶対 path や範囲外を指す id は拒否する。
fn require_repository_id(id: &str) -> Result<(), BackendStateError> {
    if id == "root" {
        return Ok(());
    }
    if let Some(path) = id.strip_prefix("path:") {
        let parsed =
            WorkspaceRelativePath::parse(path).map_err(|_| BackendStateError::WorkspaceDenied)?;
        if parsed.as_str() != path {
            return Err(BackendStateError::WorkspaceDenied);
        }
        return Ok(());
    }
    Err(BackendStateError::WorkspaceDenied)
}

impl BackendState {
    /// git 拡張が発行した extension.event を既存の `git.*` event へ再配信する。
    ///
    /// 既知の git topic は `EventBody::Git*` へ翻訳して publish し、それ以外の
    /// topic は従来どおり `extension.event` として配信する。stale な status や
    /// 変化のない一覧では event を発行せず、連番の基準だけを返す。
    pub(crate) fn publish_git_bridge_event(
        &mut self,
        workspace_id: &WorkspaceId,
        extension_id: &str,
        topic: &str,
        payload: client_api::ExtensionEventPayload,
    ) -> Result<(Vec<PublishedEvent>, EventSequence), BackendStateError> {
        let workspace = self
            .workspaces
            .get_mut(workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        let watermark = workspace.events.watermark();
        match topic {
            GIT_STATUS_CHANGED_TOPIC => {
                let repository: client_api::git::GitRepositoryStatus =
                    serde_json::from_value(payload.into_value())
                        .map_err(|_| BackendStateError::InvalidExtensionEvent)?;
                require_repository_id(&repository.repository_id)?;
                if let Some(worktree) = &repository.status.worktree_id {
                    crate::operations::require_safe_id(worktree.as_str())?;
                }
                match workspace
                    .git
                    .accept(repository.repository_id, repository.status)
                {
                    Some(repository) => {
                        let event = workspace.publish(EventBody::GitStatusChanged {
                            workspace_id: workspace_id.clone(),
                            repository,
                        })?;
                        let sequence = event.event.event_sequence;
                        Ok((vec![event], sequence))
                    }
                    None => Ok((Vec::new(), watermark)),
                }
            }
            GIT_REPOSITORIES_CHANGED_TOPIC => {
                let payload: RepositoriesChangedPayload =
                    serde_json::from_value(payload.into_value())
                        .map_err(|_| BackendStateError::InvalidExtensionEvent)?;
                for repository in &payload.repositories {
                    require_repository_id(&repository.id)?;
                }
                if workspace.git.apply_repositories(&payload.repositories) {
                    let event = workspace.publish(EventBody::GitRepositoriesChanged {
                        workspace_id: workspace_id.clone(),
                    })?;
                    let sequence = event.event.event_sequence;
                    Ok((vec![event], sequence))
                } else {
                    Ok((Vec::new(), watermark))
                }
            }
            GIT_WORKTREES_CHANGED_TOPIC => {
                let payload: WorktreesChangedPayload = serde_json::from_value(payload.into_value())
                    .map_err(|_| BackendStateError::InvalidExtensionEvent)?;
                workspace.git.apply_worktree(&payload.worktree);
                let event = workspace.publish(EventBody::GitWorktreesChanged {
                    workspace_id: workspace_id.clone(),
                })?;
                let sequence = event.event.event_sequence;
                Ok((vec![event], sequence))
            }
            _ => {
                let event = workspace.publish(EventBody::ExtensionEvent {
                    extension_id: extension_id.to_owned(),
                    topic: topic.to_owned(),
                    payload,
                })?;
                let sequence = event.event.event_sequence;
                Ok((vec![event], sequence))
            }
        }
    }

    /// Workspace 操作の結果から Git の状態とイベントを更新する。
    pub(crate) fn apply_git_updates(
        &mut self,
        workspace_id: &WorkspaceId,
        result: &client_api::WorkspaceOperationResponse,
        worktrees_changed: bool,
        events: &mut Vec<PublishedEvent>,
    ) -> Result<(), BackendStateError> {
        if worktrees_changed {
            let workspace = self
                .workspaces
                .get_mut(workspace_id)
                .ok_or(BackendStateError::WorkspaceNotFound)?;
            if let client_api::WorkspaceOperationResponse::Worktree(tree) = result {
                workspace.git.apply_worktree(tree);
            }
            events.push(workspace.publish(EventBody::GitWorktreesChanged {
                workspace_id: workspace_id.clone(),
            })?);
        }
        if let client_api::WorkspaceOperationResponse::GitRepositories(repositories) = result {
            let workspace = self
                .workspaces
                .get_mut(workspace_id)
                .ok_or(BackendStateError::WorkspaceNotFound)?;
            if workspace.git.apply_repositories(repositories) {
                events.push(workspace.publish(EventBody::GitRepositoriesChanged {
                    workspace_id: workspace_id.clone(),
                })?);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(revision: u64) -> client_api::git::GitSnapshot {
        client_api::git::GitSnapshot {
            workspace_id: editor_core::WorkspaceId::new("workspace-1"),
            worktree_id: None,
            revision,
            branch: "main".to_owned(),
            head: "abc123".to_owned(),
            files: Vec::new(),
        }
    }

    #[test]
    fn stale_status_is_rejected_after_a_newer_one() {
        let mut state = GitState::default();
        assert!(state.accept("root".to_owned(), snapshot(2)).is_some());
        assert!(state.accept("root".to_owned(), snapshot(1)).is_none());
        assert_eq!(state.statuses().count(), 1);
        assert_eq!(state.statuses().next().unwrap().status.revision, 2);
    }

    #[test]
    fn discarded_worktree_status_is_dropped_and_not_restored() {
        let mut state = GitState::default();
        let worktree = client_api::git::WorktreeSnapshot {
            workspace_id: editor_core::WorkspaceId::new("workspace-1"),
            worktree_id: editor_core::TaskId::new("task-1"),
            base_commit: "abc123".to_owned(),
            state: client_api::git::WorktreeState::Active,
            conflict: None,
        };
        assert!(
            state
                .accept("worktree:task-1".to_owned(), snapshot(1))
                .is_some()
        );

        let discarded = client_api::git::WorktreeSnapshot {
            state: client_api::git::WorktreeState::Discarded,
            ..worktree.clone()
        };
        state.apply_worktree(&discarded);

        assert!(
            state
                .accept("worktree:task-1".to_owned(), snapshot(2))
                .is_none()
        );
        assert_eq!(state.statuses().count(), 0);
    }

    #[test]
    fn unknown_repository_is_ignored_until_it_is_listed() {
        let mut state = GitState::default();
        state.apply_repositories(&[client_api::git::GitRepositorySnapshot {
            id: "root".to_owned(),
            path: None,
        }]);

        assert!(state.accept("path:other".to_owned(), snapshot(1)).is_none());
        assert!(state.accept("root".to_owned(), snapshot(1)).is_some());
    }

    #[test]
    fn repository_ids_must_be_wire_safe() {
        assert!(require_repository_id("root").is_ok());
        assert!(require_repository_id("path:frontend/app").is_ok());
        assert!(require_repository_id("path:../escape").is_err());
        assert!(require_repository_id("/absolute").is_err());
        assert!(require_repository_id("worktree:task-1").is_err());
    }
}
