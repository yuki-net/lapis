use client_ui_kit::{components::panel_empty_state, theme, tokens};
use ext_git_contract::{ChangeKind, ConflictSide, GitAction, GitFileSnapshot};
use gpui::{Context, div, prelude::*, px};

use super::widgets::{badge, card, group_title, muted_text, operation_button, section_title};
use super::{FILES_PANE_BASIS, FILES_PANE_MIN_WIDTH, MONO_FONT_FAMILY};
use crate::state::{GitFeature, GitInputKind, GitOperation};
use crate::{change_color, change_label};

impl GitFeature {
    /// 変更ファイルと差分を横に並べる。幅が足りない場合は縦に積む。
    pub(super) fn render_panes(&self, cx: &mut Context<Self>) -> gpui::Div {
        let files_pane = div()
            .id("git-files-pane")
            .debug_selector(|| "git-files-pane".into())
            .flex()
            .flex_col()
            .gap(tokens::spacing::SM)
            .flex_1()
            .flex_basis(FILES_PANE_BASIS)
            .min_w(FILES_PANE_MIN_WIDTH)
            .min_h(px(0.0))
            .child(self.render_commit_pane(cx))
            .child(self.render_changes_pane(cx))
            .child(self.render_operations_pane(cx));
        div()
            .flex()
            .flex_wrap()
            .items_start()
            .gap(tokens::spacing::MD)
            .w_full()
            .min_w(px(0.0))
            .child(files_pane)
            .child(self.render_diff_pane(cx))
    }

    /// 主操作であるCommitを独立した枠に置き、状態を1行で示す。
    fn render_commit_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme::colors(cx);
        let status = self.selected_status();
        let staged = status.map_or(0, |status| {
            status.files.iter().filter(|file| file.staged).count()
        });
        let hint = match status {
            None => "作業対象を選ぶとCommitできます",
            Some(_) if staged == 0 => {
                "Stage済みの変更がありません。Commitする変更を先にStageしてください"
            }
            Some(_) => "Stage済みの変更をCommitします",
        };
        card(cx)
            .child(section_title("Commit", cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(tokens::spacing::XS)
                    .child(
                        operation_button("git-commit", "Commit…", true, cx).on_click(cx.listener(
                            |this, _, _, cx| this.prompt_input(GitInputKind::Commit, cx),
                        )),
                    )
                    .child(badge(
                        format!("Stage済み {staged} 件"),
                        if staged > 0 {
                            colors.text_positive
                        } else {
                            colors.text_secondary
                        },
                        if staged > 0 {
                            colors.positive_background
                        } else {
                            colors.background_tertiary
                        },
                    )),
            )
            .child(muted_text(hint, cx))
    }

    /// 変更ファイルをステージ状態ごとに並べ、行から差分とStage操作へ到達させる。
    fn render_changes_pane(&self, cx: &mut Context<Self>) -> gpui::Div {
        let colors = theme::colors(cx);
        let Some(status) = self.selected_status() else {
            return card(cx)
                .child(section_title("変更ファイル", cx))
                .child(panel_empty_state(
                    "⑂",
                    "Git repositoryを確認中です",
                    "Project / Taskの操作対象を選択してください",
                    cx,
                ));
        };
        let files = status.files.clone();
        let mut pane = card(cx).child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(tokens::spacing::XS)
                .child(section_title("変更ファイル", cx))
                .child(badge(
                    format!("{} 件", files.len()),
                    colors.text_secondary,
                    colors.background_tertiary,
                )),
        );
        if files.is_empty() {
            return pane.child(muted_text("変更はありません", cx));
        }
        let staged = files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.staged)
            .map(|(index, file)| (index, file.clone()))
            .collect::<Vec<_>>();
        let unstaged = files
            .iter()
            .enumerate()
            .filter(|(_, file)| !file.staged)
            .map(|(index, file)| (index, file.clone()))
            .collect::<Vec<_>>();
        for (title, group) in [("Stage済み", staged), ("未Stage", unstaged)] {
            if group.is_empty() {
                continue;
            }
            let count = group.len();
            let mut rows = div().flex().flex_col().gap(tokens::spacing::XS);
            for (index, file) in group {
                rows = rows.child(self.render_file_row(index, file, cx));
            }
            pane = pane.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(tokens::spacing::XS)
                    .child(group_title(format!("{title}（{count}）"), cx))
                    .child(rows),
            );
        }
        pane
    }

    fn render_file_row(
        &self,
        index: usize,
        file: GitFileSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = theme::colors(cx);
        let staged = file.staged;
        let diff_path = file.path.clone();
        let stage_path = file.path.clone();
        let mut row = div()
            .id(("git-file", index))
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
                    .child(badge(
                        change_label(file.kind),
                        change_color(file.kind, cx),
                        colors.background_tertiary,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .font_family(MONO_FONT_FAMILY)
                            .text_size(tokens::typography::FONT_XS)
                            .text_color(colors.text_primary)
                            .child(file.path.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(tokens::spacing::XS)
                    .child(
                        operation_button(format!("git-file-diff-{index}"), "Diff", false, cx)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.execute_action(
                                    GitAction::Diff {
                                        path: diff_path.clone(),
                                        staged,
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        operation_button(
                            format!("git-file-stage-{index}"),
                            if staged { "Unstage" } else { "Stage" },
                            true,
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.execute_action(
                                    if staged {
                                        GitAction::Unstage {
                                            path: stage_path.clone(),
                                        }
                                    } else {
                                        GitAction::Stage {
                                            path: stage_path.clone(),
                                        }
                                    },
                                    window,
                                    cx,
                                );
                            },
                        )),
                    ),
            );
        if file.kind == ChangeKind::Conflicted {
            let ours = file.path.clone();
            let theirs = file.path.clone();
            row = row
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(tokens::spacing::XS)
                        .child(
                            operation_button(
                                format!("git-file-ours-{index}"),
                                "Oursを採用…",
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.execute_action(
                                        GitAction::Resolve {
                                            path: ours.clone(),
                                            side: ConflictSide::Ours,
                                        },
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            operation_button(
                                format!("git-file-theirs-{index}"),
                                "Theirsを採用…",
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.execute_action(
                                        GitAction::Resolve {
                                            path: theirs.clone(),
                                            side: ConflictSide::Theirs,
                                        },
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        ),
                )
                .child(muted_text(
                    "エディタで修正して保存した後、Stage → Commitでも解消できます。",
                    cx,
                ));
        }
        if let Some(worktree) = self.target.clone() {
            let path = file.path.clone();
            row = row.child(
                operation_button(
                    format!("git-file-import-{index}"),
                    "登録環境へ取込…",
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_operation(
                        GitOperation::Import(worktree.clone(), path.clone()),
                        format!("Worktree {} の {} を取込", worktree.as_str(), path),
                        window,
                        cx,
                    );
                })),
            );
        }
        row
    }
}
