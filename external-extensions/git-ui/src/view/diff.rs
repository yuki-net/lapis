use client_ui_kit::{theme, tokens};
use ext_git_contract::GitAction;
use gpui::{App, Context, div, prelude::*, px};

use super::widgets::{badge, card, muted_text, operation_button, section_title};
use super::{DIFF_PANE_BASIS, DIFF_PANE_MIN_WIDTH, MONO_FONT_FAMILY};
use crate::state::GitFeature;

impl GitFeature {
    /// 差分を行番号つきで表示し、hunkヘッダからhunk単位のStageへ到達させる。
    pub(super) fn render_diff_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx);
        let pane = div()
            .id("git-diff-pane")
            .debug_selector(|| "git-diff-pane".into())
            .flex()
            .flex_col()
            .gap(tokens::spacing::XS)
            .flex_1()
            .flex_basis(DIFF_PANE_BASIS)
            .min_w(DIFF_PANE_MIN_WIDTH)
            .min_h(px(0.0));
        let (Some(diff), Some(selection)) = (
            self.snapshot.selected_diff.clone(),
            self.snapshot.inspection.clone(),
        ) else {
            return pane.child(card(cx).child(section_title("Diff", cx)).child(muted_text(
                "変更ファイルの「Diff」を選ぶと、ここに内容を表示します",
                cx,
            )));
        };
        let target_matches = selection.repository_id.is_none() && selection.worktree == self.target;
        let pane = pane.child(
            card(cx)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(tokens::spacing::XS)
                        .child(section_title("Diff", cx))
                        .child(badge(
                            if selection.staged {
                                "Stage済み"
                            } else {
                                "未Stage"
                            },
                            colors.text_secondary,
                            colors.background_tertiary,
                        ))
                        .child(badge(
                            format!("+{}", diff.additions),
                            colors.positive_text,
                            colors.positive_background,
                        ))
                        .child(badge(
                            format!("-{}", diff.deletions),
                            colors.danger_text,
                            colors.danger_background,
                        ))
                        .when(diff.binary, |row| {
                            row.child(badge(
                                "バイナリ",
                                colors.text_secondary,
                                colors.background_tertiary,
                            ))
                        })
                        .when(!target_matches, |row| {
                            row.child(badge(
                                "別の作業対象",
                                colors.warning_text,
                                colors.warning_background,
                            ))
                        }),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .truncate()
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(tokens::typography::FONT_XS)
                        .text_color(colors.text_primary)
                        .child(diff.path.clone()),
                ),
        );
        if diff.binary {
            return pane.child(muted_text("バイナリのためDiffを表示できません", cx));
        }
        if diff.patch.trim().is_empty() {
            return pane.child(muted_text("Diffはありません", cx));
        }
        let patch = std::sync::Arc::new(diff.patch.clone());
        let path = selection.path.clone();
        let staged = selection.staged;
        let mut rows = div().flex().flex_col().w_full().min_w(px(0.0));
        for row in diff_rows(&diff.patch) {
            rows = rows.child(match row {
                DiffRow::Meta { text } => diff_meta_row(text, cx).into_any_element(),
                DiffRow::Hunk { index, header } => {
                    let mut hunk = div()
                        .id(("git-hunk", index))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(tokens::spacing::XS)
                        .px(tokens::spacing::XS)
                        .py(px(1.0))
                        .rounded(tokens::radius::XS)
                        .bg(colors.background_tertiary)
                        .child(badge(
                            format!("Hunk {}", index + 1),
                            colors.info_text,
                            colors.info_background,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .font_family(MONO_FONT_FAMILY)
                                .text_size(tokens::typography::FONT_XS)
                                .text_color(colors.info_text)
                                .child(header.to_owned()),
                        );
                    if target_matches {
                        let patch = patch.clone();
                        let path = path.clone();
                        hunk = hunk.child(
                            operation_button(
                                format!("git-hunk-stage-{index}"),
                                if staged {
                                    "このHunkをUnstage"
                                } else {
                                    "このHunkをStage"
                                },
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.execute_action(
                                        GitAction::StageHunk {
                                            path: path.clone(),
                                            staged,
                                            hunk: index,
                                            expected_patch: patch.as_ref().clone(),
                                        },
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        );
                    }
                    hunk.into_any_element()
                }
                DiffRow::Line { old, new, text } => {
                    render_diff_line(old, new, text, cx).into_any_element()
                }
            });
        }
        pane.child(rows)
    }
}

/// 差分1行を、旧行番号・新行番号つきで描画する。
fn render_diff_line(old: Option<usize>, new: Option<usize>, text: &str, cx: &App) -> gpui::Div {
    let colors = theme::colors(cx);
    let color = if text.starts_with('+') {
        colors.positive_text
    } else if text.starts_with('-') {
        colors.danger_text
    } else {
        colors.text_secondary
    };
    div()
        .flex()
        .items_start()
        .w_full()
        .min_w(px(0.0))
        .font_family(MONO_FONT_FAMILY)
        .text_size(tokens::typography::FONT_XS)
        .child(diff_line_number(old, cx))
        .child(diff_line_number(new, cx))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_color(color)
                .child(text.to_owned()),
        )
}

fn diff_line_number(value: Option<usize>, cx: &App) -> gpui::Div {
    div()
        .w(px(34.0))
        .flex_shrink_0()
        .text_right()
        .text_color(theme::colors(cx).text_tertiary)
        .child(value.map(|value| value.to_string()).unwrap_or_default())
}

fn diff_meta_row(text: &str, cx: &App) -> gpui::Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .font_family(MONO_FONT_FAMILY)
        .text_size(tokens::typography::FONT_XS)
        .text_color(theme::colors(cx).text_tertiary)
        .child(text.to_owned())
}

#[derive(Debug, PartialEq, Eq)]
enum DiffRow<'a> {
    /// ファイルヘッダなど、行番号を持たない行。
    Meta { text: &'a str },
    /// hunkヘッダ。`index` は patch 内の `@@ ` 行の出現順で、StageHunk の指定と一致する。
    Hunk { index: usize, header: &'a str },
    /// 追加・削除・文脈の各行。`text` は +/-/空白を含む元の行。
    Line {
        old: Option<usize>,
        new: Option<usize>,
        text: &'a str,
    },
}

/// patchを行単位へ分解し、hunkヘッダと行番号を付ける。
///
/// `index` は `patch.lines()` の `@@ ` 行を0から数えた値と一致させ、
/// `GitAction::StageHunk` の指定を従来と同じ意味に保つ。
fn diff_rows(patch: &str) -> Vec<DiffRow<'_>> {
    let mut rows = Vec::new();
    let mut old_line = 0;
    let mut new_line = 0;
    let mut in_hunk = false;
    let mut hunk_index = 0;
    for line in patch.lines() {
        if line.starts_with("diff --git ") || line.starts_with("index ") {
            in_hunk = false;
            rows.push(DiffRow::Meta { text: line });
            continue;
        }
        if line.starts_with("@@ ") {
            if let Some((old, new)) = hunk_start(line) {
                old_line = old;
                new_line = new;
            }
            in_hunk = true;
            rows.push(DiffRow::Hunk {
                index: hunk_index,
                header: line,
            });
            hunk_index += 1;
            continue;
        }
        if !in_hunk {
            rows.push(DiffRow::Meta { text: line });
            continue;
        }
        if line.starts_with('+') {
            rows.push(DiffRow::Line {
                old: None,
                new: Some(new_line),
                text: line,
            });
            new_line += 1;
        } else if line.starts_with('-') {
            rows.push(DiffRow::Line {
                old: Some(old_line),
                new: None,
                text: line,
            });
            old_line += 1;
        } else if line.starts_with(' ') || line.is_empty() {
            rows.push(DiffRow::Line {
                old: Some(old_line),
                new: Some(new_line),
                text: line,
            });
            old_line += 1;
            new_line += 1;
        } else {
            // "\ No newline at end of file" など、行番号を持たない注記。
            rows.push(DiffRow::Meta { text: line });
        }
    }
    rows
}

/// `@@ -old,count +new,count @@` から開始行を取り出す。
fn hunk_start(header: &str) -> Option<(usize, usize)> {
    let mut fields = header.split_whitespace();
    if fields.next()? != "@@" {
        return None;
    }
    let old = hunk_start_of(fields.next()?, '-')?;
    let new = hunk_start_of(fields.next()?, '+')?;
    Some((old, new))
}

fn hunk_start_of(field: &str, sign: char) -> Option<usize> {
    field
        .strip_prefix(sign)?
        .split(',')
        .next()?
        .parse::<usize>()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "\
diff --git a/src/main.rs b/src/main.rs
index 1111111..2222222 100644
--- a/src/main.rs
+++ b/src/main.rs
@@ -3,3 +3,4 @@ fn main() {
 let a = 1;
-let b = 2;
+let b = 3;
+let c = 4;
@@ -10,2 +11,2 @@ fn other() {
 same();
-old();
+new();
";

    #[test]
    fn diff_rows_keep_patch_order_numbering_and_hunk_indices() {
        let rows = diff_rows(PATCH);
        assert!(matches!(rows[0], DiffRow::Meta { text } if text.starts_with("diff --git ")));
        assert!(matches!(&rows[1], DiffRow::Meta { text } if text.starts_with("index ")));
        assert!(matches!(&rows[4], DiffRow::Hunk { index: 0, .. }));
        assert_eq!(
            &rows[5..9],
            &[
                DiffRow::Line {
                    old: Some(3),
                    new: Some(3),
                    text: " let a = 1;",
                },
                DiffRow::Line {
                    old: Some(4),
                    new: None,
                    text: "-let b = 2;",
                },
                DiffRow::Line {
                    old: None,
                    new: Some(4),
                    text: "+let b = 3;",
                },
                DiffRow::Line {
                    old: None,
                    new: Some(5),
                    text: "+let c = 4;",
                },
            ]
        );
        assert!(matches!(&rows[9], DiffRow::Hunk { index: 1, .. }));
        assert_eq!(
            rows[10],
            DiffRow::Line {
                old: Some(10),
                new: Some(11),
                text: " same();",
            }
        );
        assert_eq!(
            rows[11],
            DiffRow::Line {
                old: Some(11),
                new: None,
                text: "-old();",
            }
        );
        assert_eq!(
            rows[12],
            DiffRow::Line {
                old: None,
                new: Some(12),
                text: "+new();",
            }
        );
    }

    #[test]
    fn hunk_indices_match_the_enumeration_used_for_stage_hunk() {
        let expected = PATCH
            .lines()
            .filter(|line| line.starts_with("@@ "))
            .enumerate()
            .collect::<Vec<_>>();
        let actual = diff_rows(PATCH)
            .into_iter()
            .filter_map(|row| match row {
                DiffRow::Hunk { index, header } => Some((index, header)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }

    #[test]
    fn hunk_header_and_single_line_counts_are_parsed() {
        assert_eq!(hunk_start("@@ -3,3 +4,4 @@ fn main() {"), Some((3, 4)));
        assert_eq!(hunk_start("@@ -10 +11 @@"), Some((10, 11)));
        assert_eq!(hunk_start("@@ -0,0 +1,2 @@"), Some((0, 1)));
        assert_eq!(hunk_start("not a hunk"), None);
    }

    #[test]
    fn no_newline_marker_and_trailing_lines_stay_readable() {
        let rows = diff_rows("@@ -1,1 +1,1 @@\n-a\n\\ No newline at end of file\n+b");
        assert_eq!(
            rows,
            vec![
                DiffRow::Hunk {
                    index: 0,
                    header: "@@ -1,1 +1,1 @@",
                },
                DiffRow::Line {
                    old: Some(1),
                    new: None,
                    text: "-a",
                },
                DiffRow::Meta {
                    text: "\\ No newline at end of file",
                },
                DiffRow::Line {
                    old: None,
                    new: Some(1),
                    text: "+b",
                },
            ]
        );
    }
}
