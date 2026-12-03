use client_ui_kit::{theme, tokens};
use ext_git_contract::GitAction;
use gpui::{Context, div, prelude::*};

use super::widgets::{badge, group_title, operation_button, section_title, shrinking_badge};
use crate::state::{GitFeature, GitInputKind, GitOperation};

impl GitFeature {
    /// Commit以外の操作を目的ごとにまとめ、変更ファイルの流れを邪魔しない位置へ下げる。
    pub(super) fn render_operations_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut pane = div()
            .flex()
            .flex_col()
            .gap(tokens::spacing::SM)
            .child(section_title("その他の操作", cx));
        pane = pane.child(self.render_action_group(
            "同期",
            vec![
                ("git-action-fetch", "Fetch", GitAction::Fetch),
                ("git-action-pull", "Pull（FF only）", GitAction::Pull),
                ("git-action-push", "Push", GitAction::Push),
            ],
            cx,
        ));
        pane = pane.child(self.render_action_group(
            "参照",
            vec![
                ("git-action-history", "履歴", GitAction::History),
                ("git-action-branches", "Branch一覧", GitAction::Branches),
                ("git-action-stashes", "Stash一覧", GitAction::Stashes),
            ],
            cx,
        ));
        pane = pane.child(self.render_prompt_group(
            "Branch",
            vec![
                (
                    "git-prompt-create-branch",
                    "Branch作成…",
                    GitInputKind::CreateBranch,
                ),
                (
                    "git-prompt-switch-branch",
                    "Branch切替…",
                    GitInputKind::SwitchBranch,
                ),
                (
                    "git-prompt-delete-branch",
                    "Branch削除…",
                    GitInputKind::DeleteBranch,
                ),
            ],
            cx,
        ));
        pane = pane.child(self.render_prompt_group(
            "Stash",
            vec![
                (
                    "git-prompt-stash-push",
                    "Stash保存…",
                    GitInputKind::StashPush,
                ),
                (
                    "git-prompt-stash-apply",
                    "Stash適用…",
                    GitInputKind::StashApply,
                ),
                (
                    "git-prompt-stash-pop",
                    "Stash取り出し…",
                    GitInputKind::StashPop,
                ),
                (
                    "git-prompt-stash-drop",
                    "Stash削除…",
                    GitInputKind::StashDrop,
                ),
            ],
            cx,
        ));
        pane = pane.child(
            div()
                .flex()
                .flex_col()
                .gap(tokens::spacing::XS)
                .child(group_title("Merge", cx))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(tokens::spacing::XS)
                        .child(
                            operation_button("git-prompt-merge", "Merge…", false, cx).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.prompt_input(GitInputKind::Merge, cx)
                                }),
                            ),
                        )
                        .child(
                            operation_button("git-action-abort-merge", "Merge中止…", false, cx)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.execute_action(GitAction::AbortMerge, window, cx)
                                })),
                        ),
                ),
        );
        pane.child(self.render_worktree_group(cx))
    }

    fn render_action_group(
        &self,
        title: &'static str,
        actions: Vec<(&'static str, &'static str, GitAction)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(tokens::spacing::XS)
            .child(group_title(title, cx))
            .child(div().flex().flex_wrap().gap(tokens::spacing::XS).children(
                actions.into_iter().map(|(id, label, action)| {
                    operation_button(id, label, false, cx).on_click(cx.listener(
                        move |this, _, window, cx| this.execute_action(action.clone(), window, cx),
                    ))
                }),
            ))
    }

    fn render_prompt_group(
        &self,
        title: &'static str,
        prompts: Vec<(&'static str, &'static str, GitInputKind)>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_col()
            .gap(tokens::spacing::XS)
            .child(group_title(title, cx))
            .child(div().flex().flex_wrap().gap(tokens::spacing::XS).children(
                prompts.into_iter().map(|(id, label, kind)| {
                    operation_button(id, label, false, cx)
                        .on_click(cx.listener(move |this, _, _, cx| this.prompt_input(kind, cx)))
                }),
            ))
    }

    /// Worktreeの選択・作成・移動・削除を1か所に集める。
    fn render_worktree_group(&self, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme::colors(cx);
        let mut group = div()
            .flex()
            .flex_col()
            .gap(tokens::spacing::XS)
            .child(group_title("Worktree", cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(tokens::spacing::XS)
                    .child(
                        operation_button("git-worktree-create", "Worktree作成", false, cx)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit(GitOperation::CreateWorktree, cx)
                            })),
                    )
                    .child(
                        operation_button("git-env-select", "登録環境", self.target.is_none(), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.select_target(None, cx))),
                    )
                    .child(
                        operation_button("git-worktree-return", "Taskを登録環境へ戻す", false, cx)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.open_task_worktree(None, cx)),
                            ),
                    ),
            );
        for (index, (id, status)) in self.snapshot.worktree_statuses.iter().enumerate() {
            let select = id.clone();
            let open = id.clone();
            let remove = id.clone();
            let selected = self.target.as_ref() == Some(id);
            group = group.child(
                div()
                    .id(("git-worktree", index))
                    .flex()
                    .flex_col()
                    .gap(tokens::spacing::XS)
                    .p(tokens::spacing::XS)
                    .rounded(tokens::radius::CONTROL)
                    .border_1()
                    .border_color(colors.border_default)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(tokens::spacing::XS)
                            .child(shrinking_badge(
                                format!("Worktree {}", id.as_str()),
                                if selected {
                                    colors.info_text
                                } else {
                                    colors.text_secondary
                                },
                                if selected {
                                    colors.info_background
                                } else {
                                    colors.background_tertiary
                                },
                            ))
                            .child(shrinking_badge(
                                status.branch.clone(),
                                colors.text_secondary,
                                colors.background_tertiary,
                            ))
                            .child(badge(
                                format!("{} 件の変更", status.files.len()),
                                colors.text_secondary,
                                colors.background_tertiary,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(tokens::spacing::XS)
                            .child(
                                operation_button(
                                    format!("git-worktree-select-{index}"),
                                    "このWorktreeを選ぶ",
                                    selected,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.select_target(Some(select.clone()), cx)
                                    },
                                )),
                            )
                            .child(
                                operation_button(
                                    format!("git-worktree-open-{index}"),
                                    "このTaskで作業",
                                    false,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open_task_worktree(Some(open.clone()), cx)
                                    },
                                )),
                            )
                            .child(
                                operation_button(
                                    format!("git-worktree-discard-{index}"),
                                    "Worktree削除…",
                                    false,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.confirm_operation(
                                            GitOperation::Discard(remove.clone()),
                                            format!("Worktree {}を削除", remove.as_str()),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    ),
            );
        }
        group
    }
}
