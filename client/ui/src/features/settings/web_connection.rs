//! 設定の「Web 接続」ページにある接続情報の表示。
//!
//! ページ URL の編集・コピー・ブラウザーでの表示をここにまとめる。

use super::web::WebValueCopy;
use super::*;
use client_ui_kit::theme;
use gpui::{Context, div, px};

impl SettingsFeature {
    /// 表示中のページ URL をクリップボードへ書き、画面にも知らせる。
    pub(super) fn copy_web_url(
        &mut self,
        value: String,
        copied_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        if value.is_empty() {
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
        self.web_message = self.t(copied_key);
        cx.notify();
    }

    /// 現在の接続情報を示すページ。ページ URL は設定値（Web では開いている URL）。
    ///
    /// コピーは invite を発行して接続 URL（ページ URL + fragment）をコピーする。
    pub(super) fn render_web_connection_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut container = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(theme::colors(cx).text_primary)
                            .child(self.t("settings.page.connection.web")),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme::colors(cx).text_tertiary)
                            .child(self.t("settings.page.connection.web.description")),
                    ),
            );
        let Some(access) = self.web_access() else {
            return container.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("settings.web.unavailable")),
            );
        };
        // Web では実際に開いているページ URL をそのまま使う。Desktop は設定値から組み立てる。
        let page_url = access.page_url(None).unwrap_or_else(|| self.web_page_url());

        // Desktop ではページ URL を設定値として編集できる。
        if self.web.is_some()
            && let Some(definition) = protocol_types::settings::catalog()
                .definition(protocol_types::settings::WEB_PAGE_URL)
        {
            container = container.child(self.render_field(definition, cx));
        }

        container = container.child(self.render_web_value_row(
            "web-page-url",
            "settings.web.page-url",
            Some(page_url.clone()),
            WebValueCopy {
                label: "settings.web.copy-page-url",
                copied_label: "settings.web.copied",
                operation: self.web.as_ref().map(|_| WebOperation::Invite),
            },
            cx,
        ));

        container = container.child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .id("web-open-browser")
                        .debug_selector(|| "web-open-browser".into())
                        .px_3()
                        .py_2()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme::colors(cx).border_default)
                        .bg(theme::colors(cx).background_secondary)
                        .text_size(px(12.0))
                        .text_color(theme::colors(cx).text_primary)
                        .child(self.t("settings.web.open"))
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::colors(cx).button_background_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.open_url(&page_url);
                            this.web_message = this.t("settings.web.opened");
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme::colors(cx).text_tertiary)
                        .child(self.web_message.clone()),
                ),
        );

        // Desktop は接続中の Workspace をそのまま初回入力の候補として出す。
        if let Some(workspace_id) = access.workspace_id.or_else(|| self.workspace_id.clone()) {
            container = container.child(self.render_web_value_row(
                "web-workspace-id",
                "settings.web.workspace-id",
                Some(workspace_id),
                WebValueCopy {
                    label: "settings.web.copy-bridge-url",
                    copied_label: "settings.web.copied",
                    operation: None,
                },
                cx,
            ));
        }
        container
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("settings.web.hint")),
            )
            .children(
                self.render_text_edit_panel(
                    protocol_types::settings::catalog::CONNECTION_WEB_PAGE,
                    cx,
                ),
            )
    }
}
