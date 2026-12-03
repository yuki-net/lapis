use client_ui_kit::{components::action_button, theme, tokens};
use gpui::{App, Rgba, SharedString, Stateful, div, prelude::*, px};

pub(super) fn card(cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(tokens::spacing::XS)
        .w_full()
        .min_w(px(0.0))
        .p(tokens::spacing::SM)
        .rounded(tokens::radius::PANEL)
        .border_1()
        .border_color(theme::colors(cx).border_default)
}

pub(super) fn section_title(label: &'static str, cx: &App) -> gpui::Div {
    div()
        .text_size(tokens::typography::FONT_SM)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme::colors(cx).text_primary)
        .child(label)
}

pub(super) fn group_title(label: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_size(tokens::typography::FONT_XS)
        .text_color(theme::colors(cx).text_secondary)
        .child(label.into())
}

pub(super) fn muted_text(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .text_size(tokens::typography::FONT_XS)
        .text_color(theme::colors(cx).text_tertiary)
        .child(text.into())
}

pub(super) fn message_banner(message: String, cx: &App) -> gpui::Div {
    let colors = theme::colors(cx);
    div()
        .flex()
        .items_center()
        .gap(tokens::spacing::XS)
        .px(tokens::spacing::SM)
        .py(tokens::spacing::XS)
        .rounded(tokens::radius::CONTROL)
        .bg(colors.danger_background)
        .text_size(tokens::typography::FONT_XS)
        .text_color(colors.danger_text)
        .child(message)
}

pub(super) fn badge(label: impl Into<SharedString>, text: Rgba, background: Rgba) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(tokens::spacing::XS)
        .py(px(1.0))
        .rounded(tokens::radius::CONTROL)
        .bg(background)
        .text_size(tokens::typography::FONT_XS)
        .text_color(text)
        .whitespace_nowrap()
        .child(label.into())
}

/// 長さが外由来で読めない可能性があるBadge（パスなど）。
///
/// 幅を親に合わせて縮め、はみ出す分だけ省略する。`badge` の `flex_shrink_0` は
/// 短い固定ラベル用で、長いパスに使うとPanelの横スクロールを強制してしまう。
pub(super) fn shrinking_badge(
    label: impl Into<SharedString>,
    text: Rgba,
    background: Rgba,
) -> gpui::Div {
    div()
        .min_w(px(0.0))
        .px(tokens::spacing::XS)
        .py(px(1.0))
        .rounded(tokens::radius::CONTROL)
        .bg(background)
        .text_size(tokens::typography::FONT_XS)
        .text_color(text)
        .truncate()
        .child(label.into())
}

/// 操作ボタンに到達確認用のselectorを付ける。ラベルだけでは行ごとに重複するため。
pub(super) fn operation_button(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    primary: bool,
    cx: &App,
) -> Stateful<gpui::Div> {
    let id = id.into();
    action_button(label, primary, cx).debug_selector(move || id)
}
