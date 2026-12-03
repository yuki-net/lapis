use ext_git_contract::{GitAction, GitActionRequest};
use gpui::{Context, PromptButton, PromptLevel, Window};

use super::{GitFeature, GitOperation};

impl GitFeature {
    pub(crate) fn execute_repository_action(
        &mut self,
        repository_id: String,
        action: GitAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(workspace), Some(status)) = (
            self.workspace.clone(),
            self.repository_status(&repository_id),
        ) else {
            return;
        };
        let head = status.head.clone();
        let request = GitActionRequest {
            expected_head: action.is_mutation().then_some(head.clone()),
            action: action.clone(),
        };
        if !action.needs_confirmation() {
            self.submit(GitOperation::RepositoryAction(repository_id, request), cx);
            return;
        }
        let operation = match &action {
            GitAction::Restore { path, .. } => format!("Restore {path}"),
            GitAction::Amend { .. } => "Amend".to_owned(),
            _ => format!("{:?}", action),
        };
        let detail = format!("Repository: {}\n{}", repository_id, operation);
        let answer = window.prompt(
            PromptLevel::Warning,
            "Git operation?",
            Some(&detail),
            &[PromptButton::new("Run"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |feature, cx| {
                if feature.workspace.as_ref() == Some(&workspace)
                    && feature
                        .repository_status(&repository_id)
                        .map(|status| &status.head)
                        == Some(&head)
                {
                    feature.submit(GitOperation::RepositoryAction(repository_id, request), cx);
                } else {
                    feature.message = "Repository changed; choose the operation again".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn execute_action(
        &mut self,
        action: GitAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(workspace), Some(status)) = (self.workspace.clone(), self.selected_status())
        else {
            return;
        };
        let head = status.head.clone();
        let target = self.target.clone();
        let request = GitActionRequest {
            expected_head: action.is_mutation().then_some(head.clone()),
            action: action.clone(),
        };
        if !action.needs_confirmation() {
            self.submit(GitOperation::Action(target, request), cx);
            return;
        }
        let detail = format!(
            "対象: {}\nWorktree: {}\n操作: {:?}\n作業ファイルやGitの状態が変わります。",
            self.context_label,
            target.as_ref().map_or("登録した環境", |id| id.as_str()),
            action
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            "Git操作を実行しますか？",
            Some(&detail),
            &[PromptButton::new("実行"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |feature, cx| {
                if feature.workspace.as_ref() == Some(&workspace)
                    && feature.target == target
                    && feature.selected_status().map(|status| &status.head) == Some(&head)
                {
                    feature.submit(GitOperation::Action(target, request), cx);
                } else {
                    feature.message =
                        "確認中に操作対象が変わりました。操作を選び直してください".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn confirm_operation(
        &mut self,
        operation: GitOperation,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = self.workspace.clone();
        let target = self.target.clone();
        let head = self
            .snapshot
            .status
            .as_ref()
            .map(|status| status.head.clone());
        let detail = format!(
            "{}\n対象: {}\n未Commit変更やBranchに保存していないCommitがあるWorktreeは削除できません。",
            label, self.context_label
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            "Git操作を実行しますか？",
            Some(&detail),
            &[PromptButton::new("実行"), PromptButton::cancel("Cancel")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |feature, cx| {
                if feature.workspace == workspace
                    && feature.target == target
                    && feature
                        .snapshot
                        .status
                        .as_ref()
                        .map(|status| status.head.clone())
                        == head
                {
                    feature.submit(operation, cx);
                } else {
                    feature.message =
                        "確認中に操作対象が変わりました。操作を選び直してください".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
