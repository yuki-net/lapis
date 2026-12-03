use ext_git_contract::{GitAction, GitSnapshot};
use gpui::{Context, Window};
use protocol_types::editor_core::TaskId;

use super::{GitEvent, GitFeature, GitInputKind, GitInputRequest, GitOperation};

impl GitFeature {
    pub fn set_context_label(&mut self, label: String) {
        self.context_label = label;
    }
    pub(crate) fn selected_status(&self) -> Option<&GitSnapshot> {
        match self.target.as_ref() {
            None => self.snapshot.status.as_ref(),
            Some(id) => self
                .snapshot
                .worktree_statuses
                .iter()
                .find(|(target, _)| target == id)
                .map(|(_, status)| status),
        }
    }
    pub(crate) fn select_target(&mut self, target: Option<TaskId>, cx: &mut Context<Self>) {
        self.target = target;
        self.submit(GitOperation::Clear, cx);
    }
    pub(crate) fn prompt_input(&mut self, kind: GitInputKind, cx: &mut Context<Self>) {
        if let (Some(workspace), Some(status)) = (&self.workspace, self.selected_status()) {
            cx.emit(GitEvent::Input(GitInputRequest {
                kind,
                workspace: workspace.clone(),
                worktree: self.target.clone(),
                repository_id: None,
                head: status.head.clone(),
                stash_refs: self.snapshot.stash_refs.clone(),
            }));
        }
    }
    pub fn complete_input(
        &mut self,
        request: GitInputRequest,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_head = if let Some(id) = &request.repository_id {
            self.repository_status(id).map(|status| &status.head)
        } else {
            self.selected_status().map(|status| &status.head)
        };
        if self.workspace.as_ref() != Some(&request.workspace)
            || (request.repository_id.is_none() && self.target != request.worktree)
            || current_head != Some(&request.head)
        {
            self.message = "操作対象が変わりました。Git操作を選び直してください".into();
            cx.notify();
            return;
        }
        let index = || {
            let index = text
                .trim()
                .parse::<u32>()
                .map_err(|_| "Stash番号は0以上の整数で指定してください")?;
            let oid = request
                .stash_refs
                .iter()
                .find(|(number, _)| *number == index)
                .map(|(_, oid)| oid.clone())
                .ok_or("先にStash一覧を更新し、表示された番号を選んでください")?;
            Ok::<_, &str>((index, oid))
        };
        let action = match request.kind {
            GitInputKind::Commit => Ok(GitAction::Commit {
                message: text.clone(),
            }),
            GitInputKind::Amend => Ok(GitAction::Amend {
                message: text.clone(),
            }),
            GitInputKind::CreateBranch => Ok(GitAction::CreateBranch { name: text.clone() }),
            GitInputKind::SwitchBranch => Ok(GitAction::SwitchBranch { name: text.clone() }),
            GitInputKind::DeleteBranch => Ok(GitAction::DeleteBranch { name: text.clone() }),
            GitInputKind::Merge => Ok(GitAction::Merge {
                branch: text.clone(),
            }),
            GitInputKind::StashPush => Ok(GitAction::StashPush {
                message: text.clone(),
            }),
            GitInputKind::StashApply => {
                index().map(|(index, expected_oid)| GitAction::StashApply {
                    index,
                    expected_oid,
                })
            }
            GitInputKind::StashPop => index().map(|(index, expected_oid)| GitAction::StashPop {
                index,
                expected_oid,
            }),
            GitInputKind::StashDrop => index().map(|(index, expected_oid)| GitAction::StashDrop {
                index,
                expected_oid,
            }),
        };
        match action {
            Ok(action) => {
                if let Some(repository_id) = request.repository_id {
                    self.execute_repository_action(repository_id, action, window, cx);
                } else {
                    self.execute_action(action, window, cx);
                }
            }
            Err(error) => {
                self.message = error.into();
                cx.notify();
            }
        }
    }
    pub(crate) fn repository_status(&self, id: &str) -> Option<&GitSnapshot> {
        self.snapshot
            .repositories
            .iter()
            .find(|(repository, _)| repository.id == id)
            .map(|(_, status)| status)
    }
    pub(crate) fn prompt_repository_commit(
        &mut self,
        repository_id: String,
        amend: bool,
        cx: &mut Context<Self>,
    ) {
        if let (Some(workspace), Some(status)) =
            (&self.workspace, self.repository_status(&repository_id))
        {
            cx.emit(GitEvent::Input(GitInputRequest {
                kind: if amend {
                    GitInputKind::Amend
                } else {
                    GitInputKind::Commit
                },
                workspace: workspace.clone(),
                worktree: None,
                repository_id: Some(repository_id),
                head: status.head.clone(),
                stash_refs: Vec::new(),
            }));
        }
    }
}
