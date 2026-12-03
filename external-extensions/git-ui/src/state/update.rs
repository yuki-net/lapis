use std::time::Duration;

use client_ui_kit::timer::Timer;
use gpui::Context;
use protocol_types::editor_core::WorkspaceId;

use super::{GitEvent, GitFeature, GitOperation, Snapshot, merge_repository_statuses};

impl GitFeature {
    pub fn set_workspace(&mut self, workspace: Option<WorkspaceId>, cx: &mut Context<Self>) {
        if self.workspace == workspace {
            return;
        }
        self.workspace = workspace;
        self.subscription_generation = self.subscription_generation.wrapping_add(1);
        self.target = None;
        self.gate.invalidate();
        self.snapshot = Snapshot::default();
        self.message.clear();
        self.message_from_refresh = false;
        self.submit(GitOperation::Refresh, cx);
        if let Some(workspace) = self.workspace.clone() {
            self.subscribe_updates(workspace, cx);
        }
        cx.notify();
    }
    fn subscribe_updates(&mut self, workspace: WorkspaceId, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let generation = self.subscription_generation;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                let backend = backend.clone();
                let target = workspace.clone();
                let opened = executor
                    .spawn(async move { backend.subscribe(&target) })
                    .await;
                let mut subscription = match opened {
                    Ok(subscription) => subscription,
                    Err(_) => {
                        if !this
                            .update(cx, |git, _| {
                                git.workspace.as_ref() == Some(&workspace)
                                    && git.subscription_generation == generation
                            })
                            .unwrap_or(false)
                        {
                            break;
                        }
                        Timer::after(Duration::from_secs(2)).await;
                        continue;
                    }
                };
                loop {
                    let (next_subscription, update) = executor
                        .spawn(async move {
                            let update = subscription.recv_timeout(Duration::from_secs(1));
                            (subscription, update)
                        })
                        .await;
                    subscription = next_subscription;
                    let update = match update {
                        Ok(update) => update,
                        Err(_) => break,
                    };
                    // Web の購読はブラウザーを止めないため、未着なら待ちを挟む。
                    let received = update.is_some();
                    let alive = this
                        .update(cx, |git, cx| {
                            if git.workspace.as_ref() != Some(&workspace)
                                || git.subscription_generation != generation
                            {
                                return false;
                            }
                            if let Some(update) = update {
                                if matches!(
                                    update,
                                    ext_git_contract::GitUpdate::RepositoriesChanged
                                ) {
                                    return git
                                        .submit_update(GitOperation::RefreshRepositories, cx);
                                }
                                if matches!(update, ext_git_contract::GitUpdate::WorktreesChanged) {
                                    return git.submit_update(GitOperation::RefreshWorktrees, cx);
                                }
                                return git.submit_update(GitOperation::ApplyUpdate(update), cx);
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !alive {
                        if this
                            .update(cx, |git, _| {
                                git.workspace.as_ref() == Some(&workspace)
                                    && git.subscription_generation == generation
                            })
                            .unwrap_or(false)
                        {
                            break;
                        }
                        return;
                    }
                    if !received {
                        Timer::after(Duration::from_millis(100)).await;
                    }
                }
                Timer::after(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }
    pub(crate) fn submit(&mut self, operation: GitOperation, cx: &mut Context<Self>) {
        self.submit_update(operation, cx);
    }

    fn submit_update(&mut self, operation: GitOperation, cx: &mut Context<Self>) -> bool {
        let Some(workspace) = self.workspace.clone() else {
            return false;
        };
        if let GitOperation::Discard(worktree) = operation {
            cx.emit(GitEvent::DiscardWorktree {
                workspace,
                worktree,
            });
            return true;
        }
        let is_refresh = matches!(&operation, GitOperation::Refresh);
        let is_worktree_refresh = matches!(
            &operation,
            GitOperation::RefreshWorktrees
                | GitOperation::ApplyUpdate(ext_git_contract::GitUpdate::Snapshot(_))
        );
        let is_repository_refresh = matches!(
            &operation,
            GitOperation::RefreshRepositories
                | GitOperation::RescanRepositories
                | GitOperation::ApplyUpdate(ext_git_contract::GitUpdate::Snapshot(_))
        );
        let is_event = matches!(
            &operation,
            GitOperation::ApplyUpdate(_)
                | GitOperation::RefreshWorktrees
                | GitOperation::RefreshRepositories
        );
        let token = (!is_event).then(|| self.gate.issue());
        let generation = self.subscription_generation;
        if is_worktree_refresh {
            self.worktree_refresh_generation = self.worktree_refresh_generation.wrapping_add(1);
        }
        let worktree_generation = self.worktree_refresh_generation;
        if is_repository_refresh {
            self.repository_refresh_generation = self.repository_refresh_generation.wrapping_add(1);
        }
        let repository_generation = self.repository_refresh_generation;
        self.pending += 1;
        let admitted = self.worker.submit(
            cx,
            move |session| {
                if !matches!(
                    &operation,
                    GitOperation::ApplyUpdate(_)
                        | GitOperation::RefreshWorktrees
                        | GitOperation::RefreshRepositories
                        | GitOperation::RescanRepositories
                ) {
                    session
                        .refresh(&workspace)
                        .map_err(|error| error.to_string())?;
                }
                let result = match operation {
                    GitOperation::Refresh => Ok(()),
                    GitOperation::RefreshRepositories => session.rescan_repositories(),
                    GitOperation::RefreshWorktrees => session.refresh_worktrees(),
                    GitOperation::ApplyUpdate(update) => {
                        session.reconcile_git_update(update);
                        Ok(())
                    }
                    GitOperation::Import(task, path) => session.import_file(&task, &path),
                    GitOperation::Discard(_) => unreachable!("Task状態の所有者で検証する"),
                    GitOperation::Action(worktree, request) => {
                        session.execute_action(worktree.as_ref(), request)
                    }
                    GitOperation::RepositoryAction(repository_id, request) => {
                        session.execute_repository_action(&repository_id, request)
                    }
                    GitOperation::RescanRepositories => session.rescan_repositories(),
                    GitOperation::Clear => {
                        session.clear_inspection();
                        Ok(())
                    }
                    GitOperation::CreateWorktree => session.create_worktree(),
                };
                result.map_err(|error| error.to_string())?;
                Ok(Snapshot {
                    status: session.status().cloned(),
                    repositories: session.repository_statuses().to_vec(),
                    repository_errors: session
                        .repository_errors()
                        .iter()
                        .map(|(repository, error)| (repository.clone(), error.to_string()))
                        .collect(),
                    last_refresh_error: session.last_refresh_error().map(ToString::to_string),
                    worktree_statuses: session.worktree_statuses().to_vec(),
                    selected_diff: session.selected_diff().cloned(),
                    inspection: session.inspection().cloned(),
                    output: session.action_output().to_owned(),
                    stash_refs: session.stash_refs().to_vec(),
                })
            },
            move |git, result, cx| {
                git.pending = git.pending.saturating_sub(1);
                if git.subscription_generation != generation
                    || token.is_some_and(|token| !git.gate.accept(token))
                {
                    return;
                }
                match result {
                    Ok(mut snapshot) => {
                        let repository_errors = std::mem::take(&mut snapshot.repository_errors);
                        let last_refresh_error = snapshot.last_refresh_error.take();
                        if is_event {
                            if is_repository_refresh
                                && git.repository_refresh_generation == repository_generation
                            {
                                git.snapshot.repositories = merge_repository_statuses(
                                    snapshot.repositories,
                                    git.snapshot.repositories.clone(),
                                );
                            } else {
                                git.snapshot.repositories = merge_repository_statuses(
                                    git.snapshot.repositories.clone(),
                                    snapshot.repositories,
                                );
                            }
                            if snapshot.status.as_ref().is_some_and(|incoming| {
                                git.snapshot
                                    .status
                                    .as_ref()
                                    .is_none_or(|current| incoming.revision > current.revision)
                            }) {
                                git.snapshot.status = snapshot.status;
                            }
                            if is_worktree_refresh
                                && git.worktree_refresh_generation == worktree_generation
                            {
                                let mut incoming = snapshot.worktree_statuses;
                                for (id, status) in &mut incoming {
                                    if let Some((_, current)) = git
                                        .snapshot
                                        .worktree_statuses
                                        .iter()
                                        .find(|(existing, _)| existing == id)
                                        && current.revision > status.revision
                                    {
                                        *status = current.clone();
                                    }
                                }
                                git.snapshot.worktree_statuses = incoming;
                            } else {
                                for (id, incoming) in snapshot.worktree_statuses {
                                    if let Some((_, current)) = git
                                        .snapshot
                                        .worktree_statuses
                                        .iter_mut()
                                        .find(|(existing, _)| *existing == id)
                                        && incoming.revision > current.revision
                                    {
                                        *current = incoming;
                                    }
                                }
                            }
                        } else {
                            if let (Some(current), Some(incoming)) =
                                (&git.snapshot.status, &snapshot.status)
                                && incoming.revision < current.revision
                            {
                                snapshot.status = Some(current.clone());
                            }
                            if git.worktree_refresh_generation != worktree_generation {
                                snapshot.worktree_statuses = git.snapshot.worktree_statuses.clone();
                            } else {
                                for (id, incoming) in &mut snapshot.worktree_statuses {
                                    if let Some((_, current)) = git
                                        .snapshot
                                        .worktree_statuses
                                        .iter()
                                        .find(|(existing, _)| existing == id)
                                        && current.revision > incoming.revision
                                    {
                                        *incoming = current.clone();
                                    }
                                }
                            }
                            snapshot.repositories =
                                if git.repository_refresh_generation != repository_generation {
                                    merge_repository_statuses(
                                        git.snapshot.repositories.clone(),
                                        snapshot.repositories,
                                    )
                                } else {
                                    merge_repository_statuses(
                                        snapshot.repositories,
                                        git.snapshot.repositories.clone(),
                                    )
                                };
                            git.snapshot = snapshot;
                        }
                        git.snapshot.repository_errors = repository_errors;
                        git.snapshot.last_refresh_error = last_refresh_error;
                        if git.target.as_ref().is_some_and(|target| {
                            !git.snapshot
                                .worktree_statuses
                                .iter()
                                .any(|(id, _)| id == target)
                        }) {
                            git.target = None;
                        }
                        if !is_event && (!is_refresh || git.message_from_refresh) {
                            git.message.clear();
                            git.message_from_refresh = false;
                        }
                    }
                    Err(error) => {
                        if !is_event {
                            git.message = error;
                            git.message_from_refresh = is_refresh;
                        }
                    }
                }
                cx.notify();
            },
        );
        if let Err(error) = admitted {
            self.pending = self.pending.saturating_sub(1);
            if !is_event {
                self.message = error;
                self.message_from_refresh = is_refresh;
            }
            cx.notify();
            return false;
        }
        true
    }
}
