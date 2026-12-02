use super::super::*;

impl SettingsFeature {
    /// 一覧の操作欄に同梱バッジを出すか。
    ///
    /// 同梱拡張はバッジだけを表示し、操作（トグル・削除）を出さない。取り外しは
    /// Host 側で `BUNDLED_EXTENSION` として拒否される (#463) ため、この画面には
    /// 削除操作自体が無い。万一削除が試みられた場合の error は `message` にそのまま出る。
    pub(in crate::features::settings) fn bundled_badge_shown(
        entry: &client_state::HostExtension,
    ) -> bool {
        entry.bundled
    }

    /// 同梱拡張のバッジ。クリックできる操作ではない。
    pub(super) fn render_bundled_badge(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let selector = format!("extension-bundled-{id}");
        div()
            .id(gpui::SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .px_3()
            .py_2()
            .rounded(px(4.0))
            .bg(theme::colors(cx).background_secondary)
            .text_size(px(11.0))
            .text_color(theme::colors(cx).text_tertiary)
            .child(self.t("settings.extensions.bundled"))
            .into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn render_extension_action(
        &self,
        id: String,
        enabled: bool,
        allowed: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if self.extension_manager.is_none() || !allowed {
            return div()
                .text_size(px(11.0))
                .text_color(theme::colors(cx).text_tertiary)
                .child(self.t("settings.extensions.read-only"))
                .into_any_element();
        }
        let selector = format!("extension-toggle-{id}");
        div()
            .id(gpui::SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .px_3()
            .py_2()
            .rounded(px(4.0))
            .bg(theme::colors(cx).background_secondary)
            .text_size(px(12.0))
            .text_color(theme::colors(cx).text_primary)
            .child(self.t(if enabled {
                "settings.extensions.disable"
            } else {
                "settings.extensions.enable"
            }))
            .when(!self.extension_management_busy, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| {
                    this.set_extension_enabled(id.clone(), !enabled, cx)
                }))
            })
            .into_any_element()
    }

    #[cfg(target_family = "wasm")]
    pub(super) fn render_extension_action(
        &self,
        _id: String,
        _enabled: bool,
        _allowed: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if !client_state::web_host::can_manage_extensions() || !_allowed {
            return div()
                .text_size(px(11.0))
                .text_color(theme::colors(cx).text_tertiary)
                .child(self.t("settings.extensions.read-only"))
                .into_any_element();
        }
        let id = _id;
        let enabled = _enabled;
        let selector = format!("extension-toggle-{id}");
        div()
            .id(gpui::SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .px_3()
            .py_2()
            .rounded(px(4.0))
            .bg(theme::colors(cx).background_secondary)
            .text_size(px(12.0))
            .text_color(theme::colors(cx).text_primary)
            .child(self.t(if enabled {
                "settings.extensions.disable"
            } else {
                "settings.extensions.enable"
            }))
            .when(!self.extension_management_busy, |button| {
                button.on_click(cx.listener(move |this, _, _, cx| {
                    this.set_extension_enabled(id.clone(), !enabled, cx)
                }))
            })
            .into_any_element()
    }
}
