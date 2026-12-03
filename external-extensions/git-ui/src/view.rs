use super::state::GitFeature;
use client_ui_kit::tokens;
use gpui::{Context, IntoElement, Pixels, Render, Window, div, prelude::*, px};
use widgets::message_banner;

/// 変更ファイルPaneの基準幅。狭いPanelでは差分Paneの下へ回り込む。
const FILES_PANE_BASIS: Pixels = px(300.0);
/// 変更ファイルPaneを読める最小幅。これを下回るPanelではPaneを縦に積む。
const FILES_PANE_MIN_WIDTH: Pixels = px(200.0);
/// 差分Paneの基準幅。
const DIFF_PANE_BASIS: Pixels = px(360.0);
/// 差分Paneを読める最小幅。左右に並べるにはPanel幅がこの合計を超える必要がある。
const DIFF_PANE_MIN_WIDTH: Pixels = px(240.0);
const MONO_FONT_FAMILY: &str = "Cascadia Mono";
/// コマンド結果として表示する最大行数。末尾へ無制限に流れる生ログに戻さない。
const COMMAND_OUTPUT_LINES: usize = 40;

// ラベルの表記規則: Gitの用語（Branch / Commit / Stage / Stash / Worktree / Merge / Hunk / Fetch /
// Pull / Push / Diff）は英語のまま、それを説明する語だけを日本語にする。
// `state.rs` の入力プロンプト見出し（「作成するBranch名」など）と同じ規則に揃える。

impl Render for GitFeature {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 左右の余白は panel_content が確保する。ここでは縦の余白と要素間だけを決める。
        let mut content = div()
            .id("git-content")
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.0))
            .gap(tokens::spacing::MD)
            .py(tokens::spacing::SM)
            .child(self.render_status_bar(cx));
        if !self.message.is_empty() {
            content = content.child(message_banner(self.message.clone(), cx));
        }
        content = content.child(self.render_panes(cx));
        // 生のコマンド出力は常設しない。必要時だけ開く別枠へ分離する。
        if let Some(output) = self.render_command_output(window, cx) {
            content = content.child(output);
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .child(content)
    }
}

mod diff;
mod operations;
mod output;
mod panes;
mod status;
mod widgets;

#[cfg(all(test, debug_assertions))]
mod reachability_tests;
