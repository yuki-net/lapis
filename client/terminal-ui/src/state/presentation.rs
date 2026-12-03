use super::*;

impl TerminalFeature {
    /// 設定の変更を描画へ反映する。フォントや行送りが変わると列数・行数も変わる。
    pub(super) fn apply_terminal_appearance(
        &mut self,
        values: &ResolvedSettings,
        cx: &mut gpui::Context<Self>,
    ) {
        let family: gpui::SharedString = terminal_font_family(values)
            .unwrap_or_else(|| crate::default_font_family().to_owned())
            .into();
        let size = terminal_number(
            values,
            "font-size",
            client_state::ResolvedSettings::terminal_font_size,
        )
        .unwrap_or_else(crate::default_font_size) as f32;
        let line_height_percent = terminal_number(
            values,
            "line-height-percent",
            client_state::ResolvedSettings::terminal_line_height_percent,
        )
        .unwrap_or_else(crate::default_line_height_percent);
        let caret_shape = terminal_caret(values).unwrap_or_default();
        let default_profile =
            terminal_profile(values).map(protocol_types::terminal::TerminalProfileId::new);
        let locale_changed = self.locale.set_active(&values.locale());
        if !locale_changed
            && self.font_family == family
            && self.font_size == size
            && self.line_height_percent == line_height_percent
            && self.caret_shape == caret_shape
            && self.default_profile == default_profile
        {
            return;
        }
        self.font_family = family;
        self.font_size = size;
        self.line_height_percent = line_height_percent;
        self.caret_shape = caret_shape;
        self.default_profile = default_profile;
        self.last_metrics = None;
        self.pending_size = None;
        self.last_size = None;
        self.line_cache.clear();
        cx.notify();
    }

    pub fn refresh_extension_settings(&mut self, cx: &mut gpui::Context<Self>) {
        if let Some(values) = self
            .extension_settings
            .as_ref()
            .and_then(|session| session.resolved())
        {
            self.apply_terminal_appearance(&values, cx);
        }
    }

    /// 出力による再描画を frame 単位に集約する。
    ///
    /// 同じ frame に複数の delta が届いても notify は 1 回にし、render の冒頭で
    /// 印を戻す。render 後に届いた delta は次の frame で描画される。
    pub(super) fn request_output_render(&mut self, cx: &mut gpui::Context<Self>) {
        if self.pending_output_render {
            return;
        }
        self.pending_output_render = true;
        cx.notify();
    }

    /// アクティブな Terminal があるか。
    /// パネル内メニューの有効条件に使う。
    pub(super) fn has_active_terminal(&self) -> bool {
        self.active_id().is_some()
    }

    /// パネル内メニューの表示・有効条件に渡す現在値。
    pub(crate) fn menu_context(&self) -> protocol_types::extension_ui::MenuContext {
        let mut context = protocol_types::extension_ui::MenuContext::new();
        context.set("terminal.has-session", !self.terminals.is_empty());
        context.set("terminal.session", self.has_active_terminal());
        context.set("terminal.screen", self.active_screen().is_some());
        context.set("terminal.root", self.root.is_some());
        context
    }

    /// 終了確認ダイアログの要求 ID。結果の照合に使う。
    pub(super) fn terminate_dialog_id(&self, id: &protocol_types::terminal::TerminalId) -> String {
        format!("terminal.terminate.{}", id.as_str())
    }
}
