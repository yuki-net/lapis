use client_ui_kit::{theme, tokens};
use ext_git_contract::ChangeKind;
use gpui::{App, div, prelude::*, px};

use super::widgets::{badge, shrinking_badge};
use crate::state::GitFeature;

impl GitFeature {
    /// 現在どの作業対象の、どのBranch・CommitにいるかをBadgeで示す。
    pub(super) fn render_status_bar(&self, cx: &App) -> impl IntoElement {
        let colors = theme::colors(cx);
        let context = if self.context_label.trim().is_empty() {
            "作業対象".to_owned()
        } else {
            self.context_label.clone()
        };
        let mut bar = div()
            .id("git-status-bar")
            .debug_selector(|| "git-status-bar".into())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(tokens::spacing::XS)
            .w_full()
            .min_w(px(0.0))
            .child(shrinking_badge(
                context,
                colors.text_primary,
                colors.background_tertiary,
            ));
        bar = bar.child(match self.target.as_ref() {
            Some(target) => shrinking_badge(
                format!("Worktree {}", target.as_str()),
                colors.info_text,
                colors.info_background,
            ),
            None => badge(
                "登録環境",
                colors.text_secondary,
                colors.background_secondary,
            ),
        });
        let Some(status) = self.selected_status() else {
            return bar;
        };
        bar = bar.child(shrinking_badge(
            status.branch.clone(),
            colors.text_accent,
            colors.info_background,
        ));
        bar = bar.child(badge(
            head_label(&status.head),
            colors.text_secondary,
            colors.background_tertiary,
        ));
        let conflicts = status
            .files
            .iter()
            .filter(|file| file.kind == ChangeKind::Conflicted)
            .count();
        if status.files.is_empty() {
            bar = bar.child(badge(
                "変更なし",
                colors.text_secondary,
                colors.background_tertiary,
            ));
        } else {
            bar = bar.child(badge(
                format!("{} 件の変更", status.files.len()),
                colors.warning_text,
                colors.warning_background,
            ));
        }
        if conflicts > 0 {
            bar = bar.child(badge(
                format!("{conflicts} 件の競合"),
                colors.danger_text,
                colors.danger_background,
            ));
        }
        bar
    }
}

pub(super) fn head_label(head: &str) -> String {
    if head.is_empty() {
        "コミットなし".to_owned()
    } else {
        head.chars().take(7).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::head_label;

    #[test]
    fn short_head_is_readable_and_empty_head_is_named() {
        assert_eq!(head_label(""), "コミットなし");
        assert_eq!(head_label("0123456789abcdef"), "0123456");
    }
}
