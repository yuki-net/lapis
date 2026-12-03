use client_ui_kit::{theme, tokens};
use gpui::{Context, Window, div, prelude::*, px};

use super::widgets::{badge, group_title, muted_text, operation_button};
use super::{COMMAND_OUTPUT_LINES, MONO_FONT_FAMILY};
use crate::state::GitFeature;

impl GitFeature {
    /// 生のコマンド出力。既定では閉じた別枠に分離し、必要時だけ開く。
    ///
    /// 高さは直近の数行に限り、履歴やStash一覧のような確認用途だけに使う。
    pub(super) fn render_command_output(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let output = &self.snapshot.output;
        if output.trim().is_empty() {
            return None;
        }
        let colors = theme::colors(cx);
        // 開閉はViewの状態ではなく、この要素の寿命に閉じた状態として持つ。
        let open = window.use_keyed_state("git-output-open", cx, |_, _| false);
        let is_open = *open.read(cx);
        let lines = output.lines().collect::<Vec<_>>();
        let start = lines.len().saturating_sub(COMMAND_OUTPUT_LINES);
        let mut header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(tokens::spacing::XS)
            .child(group_title("コマンド出力", cx))
            .child(badge(
                format!("{} 行", lines.len()),
                colors.text_tertiary,
                colors.background_tertiary,
            ));
        if start > 0 {
            header = header.child(badge(
                format!("末尾 {COMMAND_OUTPUT_LINES} 行"),
                colors.text_tertiary,
                colors.background_tertiary,
            ));
        }
        header = header.child(
            operation_button(
                "git-output-toggle",
                if is_open { "閉じる" } else { "表示" },
                false,
                cx,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                open.update(cx, |open, cx| {
                    *open = !*open;
                    cx.notify();
                });
            })),
        );
        let mut pane = div()
            .flex()
            .flex_col()
            .gap(tokens::spacing::XS)
            .w_full()
            .min_w(px(0.0))
            .p(tokens::spacing::SM)
            .rounded(tokens::radius::PANEL)
            .border_1()
            .border_color(colors.border_default)
            .child(header);
        if is_open {
            pane = pane.child(
                div()
                    .id("git-output-body")
                    .debug_selector(|| "git-output-body".into())
                    .flex()
                    .flex_col()
                    .font_family(MONO_FONT_FAMILY)
                    .text_size(tokens::typography::FONT_XS)
                    .text_color(colors.text_secondary)
                    .children(
                        lines[start..]
                            .iter()
                            .map(|line| div().child((*line).to_owned())),
                    ),
            );
        } else {
            // 閉じているあいだも、結果が残っていることだけは分かるようにする。
            pane = pane.child(muted_text(
                "履歴・Branch一覧・Stash一覧の結果を確認するときに開きます。",
                cx,
            ));
        }
        Some(pane)
    }
}
