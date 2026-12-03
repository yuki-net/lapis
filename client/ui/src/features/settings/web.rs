use super::*;
use crate::client_adapter::ClientWorker;
use client_state::{HostDevice, WEB_PAGE_PORT, WebAccessControl};
use client_ui_kit::theme;
use gpui::{Context, div, px};
use std::sync::Arc;

/// 値のコピー操作。`operation` があれば値を直接コピーせず、その操作へ委ねる。
struct WebValueCopy {
    label: &'static str,
    copied_label: &'static str,
    operation: Option<WebOperation>,
}

#[derive(Clone)]
pub(super) enum WebOperation {
    Refresh,
    Invite,
    Revoke(String),
}

struct WebResult {
    devices: Result<Vec<HostDevice>, String>,
    invitation: Option<zeroize::Zeroizing<String>>,
}

pub(super) struct WebState {
    pub(super) worker: ClientWorker<Arc<dyn WebAccessControl>>,
    pub(super) devices: Vec<HostDevice>,
    /// 直近に発行した invite v2 の接続 URL。ページ URL とは別に保持する。
    pub(super) connection_url: Option<String>,
    pub(super) busy: bool,
    pub(super) generation: u64,
    pub(super) message: String,
}

impl SettingsFeature {
    /// Web ページの URL。設定値が無ければ既定ポートの loopback を返す。
    pub(super) fn web_page_url(&self) -> String {
        self.values
            .web_page_url()
            .unwrap_or_else(|| format!("http://localhost:{WEB_PAGE_PORT}/"))
    }

    pub(super) fn web_request(&mut self, operation: WebOperation, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let page_url = self.web_page_url();
        let Some(web) = &mut self.web else { return };
        if web.busy {
            return;
        }
        web.busy = true;
        web.message.clear();
        let generation = web.generation;
        let worker = web.worker.clone();
        let admitted = worker.submit(
            cx,
            move |access| {
                let invitation = match operation {
                    WebOperation::Refresh => None,
                    WebOperation::Invite => Some(access.invite(&root, &page_url)?),
                    WebOperation::Revoke(id) => {
                        access.revoke(&root, &id)?;
                        None
                    }
                };
                // 操作自体が成功していれば、端末一覧の取得失敗で招待を捨てない。
                Ok(WebResult {
                    devices: access.devices(&root),
                    invitation,
                })
            },
            move |this, result, cx| {
                let copied = this.t("settings.web.copied");
                let Some(web) = &mut this.web else { return };
                if web.generation != generation {
                    return;
                }
                web.busy = false;
                match result {
                    Ok(result) => {
                        match result.devices {
                            Ok(devices) => web.devices = devices,
                            Err(error) => web.message = error,
                        }
                        if let Some(invitation) = result.invitation {
                            let value = invitation.to_string();
                            web.connection_url = Some(value.clone());
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(value));
                            web.message = copied;
                        }
                    }
                    Err(error) => web.message = error,
                }
                cx.notify();
            },
        );
        if let Err(error) = admitted
            && let Some(web) = &mut self.web
        {
            web.busy = false;
            web.message = error;
        }
        cx.notify();
    }

    fn web_button(
        &self,
        id: &'static str,
        label: &str,
        operation: WebOperation,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .debug_selector(|| id.into())
            .px_3()
            .py_2()
            .rounded(px(6.0))
            .bg(theme::colors(cx).background_tertiary)
            .text_color(if enabled {
                theme::colors(cx).text_primary
            } else {
                theme::colors(cx).text_tertiary
            })
            .child(self.t(label))
            .when(enabled, |button| {
                // focusable によりフォーカス中の Enter/Space が on_click を呼ぶ、E
                button.focusable().cursor_pointer().on_click(
                    cx.listener(move |this, _, _, cx| this.web_request(operation.clone(), cx)),
                )
            })
    }

    /// Web 招待と端末管理のページ。ページ配信の開始/停止は持たない。
    pub(super) fn render_web_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let Some(web) = &self.web else { return div() };
        let available = self.root.is_some() && !web.busy;
        let mut content = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(self.t("settings.web.title")),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t("settings.web.description")),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.web_button(
                        "web-refresh",
                        "settings.web.refresh",
                        WebOperation::Refresh,
                        available,
                        cx,
                    ))
                    .child(self.web_button(
                        "web-invite",
                        "settings.web.invite",
                        WebOperation::Invite,
                        available,
                        cx,
                    )),
            )
            .child(div().text_size(px(12.0)).child(web.message.clone()))
            .child(
                div()
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.t("settings.web.devices")),
            );
        for (index, device) in web.devices.iter().enumerate() {
            let id = device.id.clone();
            let label = format!("{}  ·  {}  ·  {}", device.name, device.kind, device.status);
            let can_revoke = available && !device.is_current && device.status != "revoked";
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_size(px(12.0)).child(label))
                    .child(if device.is_current {
                        div()
                            .text_size(px(11.0))
                            .child(self.t("settings.web.this-device"))
                            .into_any_element()
                    } else {
                        div()
                            .id(("web-revoke", index))
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .text_color(if can_revoke {
                                theme::colors(cx).text_primary
                            } else {
                                theme::colors(cx).text_tertiary
                            })
                            .child(self.t("settings.web.revoke"))
                            .when(can_revoke, |button| {
                                button.focusable().cursor_pointer().on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.web_request(WebOperation::Revoke(id.clone()), cx)
                                    },
                                ))
                            })
                            .into_any_element()
                    }),
            );
        }
        content
    }

    /// 現在の接続情報。供給元が無い、または取得できない場合は `None`。
    pub(super) fn web_access(&self) -> Option<client_state::WebAccess> {
        self.web_access.as_ref()?.as_ref()()
    }

    /// 表示中のページ URL をクリップボードへ書き、画面にも知らせる。
    fn copy_web_url(&mut self, value: String, copied_key: &'static str, cx: &mut Context<Self>) {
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

    /// 値・コピー・動作の3点を1行に並べる。値が無いときはボタンを無効にする。
    fn render_web_value_row(
        &self,
        id: &'static str,
        label: &'static str,
        value: Option<String>,
        copy: WebValueCopy,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let shown = value.clone().unwrap_or_else(|| "-".to_owned());
        let copy_value = value.clone().unwrap_or_default();
        div()
            .p_4()
            .rounded(px(8.0))
            .border_1()
            .border_color(theme::colors(cx).border_default)
            .bg(theme::colors(cx).background_tertiary)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme::colors(cx).text_tertiary)
                    .child(self.t(label)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .id(id)
                            .debug_selector(move || id.into())
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(12.0))
                            .text_color(theme::colors(cx).text_primary)
                            .child(shown),
                    )
                    .child(
                        div()
                            .id(gpui::ElementId::Name(format!("{id}-copy").into()))
                            .debug_selector(move || format!("{id}-copy"))
                            .px_3()
                            .py_2()
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(theme::colors(cx).border_default)
                            .bg(theme::colors(cx).background_secondary)
                            .text_size(px(12.0))
                            .text_color(if value.is_some() {
                                theme::colors(cx).text_primary
                            } else {
                                theme::colors(cx).text_tertiary
                            })
                            .child(self.t(copy.label))
                            .when_some(value, |button, _value| {
                                button
                                    .cursor_pointer()
                                    .hover(|style| {
                                        style.bg(theme::colors(cx).button_background_hover)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(operation) = copy.operation.clone() {
                                            this.web_request(operation, cx);
                                        } else {
                                            this.copy_web_url(
                                                copy_value.clone(),
                                                copy.copied_label,
                                                cx,
                                            );
                                        }
                                    }))
                            }),
                    ),
            )
    }
}
