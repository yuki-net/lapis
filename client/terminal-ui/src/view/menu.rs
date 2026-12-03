use gpui::{Pixels, Window};

use super::*;

impl TerminalFeature {
    pub(super) fn render_context_menu(
        &self,
        anchor: gpui::Point<Pixels>,
        discovered: Vec<types::terminal::TerminalSnapshot>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut entries = Vec::new();
        // タブは1セッション。複数セッションを持つ旧UIは出さず、
        // 新しいシェルは新しいタブとして開く。
        entries.push(menu_entry(
            "terminal.menu.new",
            "新しいタブ",
            true,
            !self.terminals.is_empty(),
            cx,
            |this, window, cx| {
                this.request_new_tab(cx);
                ui_kit::gpui_compat::focus(window, &this.focus, cx);
            },
        ));
        // 特定の profile で始める操作は例外として残す。標準フローは自動起動。
        for profile in &self.profiles.profiles {
            let id = profile.id.clone();
            let label = format!("{} を次のタブで開く", profile.name);
            let menu_id =
                gpui::SharedString::from(format!("terminal.profile.{}", profile.id.as_str()));
            let listener = cx.listener(
                move |this: &mut TerminalFeature,
                      _: &gpui::ClickEvent,
                      window: &mut Window,
                      cx: &mut Context<TerminalFeature>| {
                    this.context_menu = None;
                    this.default_profile = Some(id.clone());
                    this.request_new_tab(cx);
                    ui_kit::gpui_compat::focus(window, &this.focus, cx);
                    cx.notify();
                },
            );
            entries.push(MenuEntry::new(
                MenuItemSpec {
                    id: menu_id,
                    label: label.into(),
                    shortcut: None,
                    icon: None,
                    enabled: true,
                    selected: self.resolved_default_profile().as_ref() == Some(&profile.id),
                    indent: 1,
                    tree: None,
                    submenu: false,
                    separator_before: false,
                },
                cx,
                move |row| row.on_click(listener).into_any_element(),
            ));
        }
        entries.push(menu_entry(
            "terminal.menu.paste",
            "貼り付け",
            true,
            true,
            cx,
            |this, window, cx| {
                this.send_clipboard(cx);
                ui_kit::gpui_compat::focus(window, &this.focus, cx);
            },
        ));
        entries.push(menu_entry(
            "terminal.menu.claim",
            "操作権を取得",
            true,
            true,
            cx,
            |this, _, cx| this.claim(cx),
        ));
        entries.push(menu_entry(
            "terminal.menu.release",
            "操作権を手放す",
            true,
            false,
            cx,
            |this, _, cx| this.release(cx),
        ));
        entries.push(menu_entry(
            "terminal.menu.copy",
            "画面をコピー",
            true,
            false,
            cx,
            |this, _, cx| {
                if let Some(screen) = this.active_screen() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(screen.plain_text()));
                }
            },
        ));
        entries.push(menu_entry_inner(
            "terminal.menu.discover",
            "Host の端末を探す",
            true,
            true,
            false,
            cx,
            |this, _, cx| this.discover(cx),
        ));
        for terminal in discovered {
            let label = format!("接続: {} ({:?})", terminal.id.as_str(), terminal.status);
            let id = terminal.id.clone();
            let listener = cx.listener(
                move |this: &mut TerminalFeature,
                      _: &gpui::ClickEvent,
                      window: &mut Window,
                      cx: &mut Context<TerminalFeature>| {
                    this.attach(id.clone(), cx);
                    this.context_menu = None;
                    ui_kit::gpui_compat::focus(window, &this.focus, cx);
                },
            );
            entries.push(MenuEntry::new(
                MenuItemSpec {
                    id: format!("terminal.attach.{}", terminal.id.as_str()).into(),
                    label: label.into(),
                    shortcut: None,
                    icon: None,
                    enabled: true,
                    selected: false,
                    indent: 1,
                    tree: None,
                    submenu: false,
                    separator_before: false,
                },
                cx,
                move |row| row.on_click(listener).into_any_element(),
            ));
        }
        entries.push(menu_entry(
            "terminal.menu.terminate",
            "終了",
            true,
            true,
            cx,
            |this, window, cx| this.confirm_terminate(window, cx),
        ));
        ui_kit::components::floating_tree(anchor, point(px(0.0), px(0.0))).child(
            div()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.context_menu = None;
                    cx.notify();
                }))
                .child(
                    Menu::new("terminal-context-menu", entries)
                        .debug_selector("terminal-context-menu")
                        .max_height_in_viewport(window),
                ),
        )
    }
}

fn menu_entry(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    separator_before: bool,
    cx: &mut Context<TerminalFeature>,
    handler: impl Fn(&mut TerminalFeature, &mut Window, &mut Context<TerminalFeature>) + 'static,
) -> MenuEntry {
    menu_entry_inner(id, label, enabled, separator_before, true, cx, handler)
}

/// `close_on_click` が false の項目は、結果を同じメニューで見せたいときに使う。
#[allow(clippy::too_many_arguments)]
fn menu_entry_inner(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    separator_before: bool,
    close_on_click: bool,
    cx: &mut Context<TerminalFeature>,
    handler: impl Fn(&mut TerminalFeature, &mut Window, &mut Context<TerminalFeature>) + 'static,
) -> MenuEntry {
    let listener = cx.listener(
        move |this: &mut TerminalFeature,
              _: &gpui::ClickEvent,
              window: &mut Window,
              cx: &mut Context<TerminalFeature>| {
            if close_on_click {
                this.context_menu = None;
            }
            handler(this, window, cx);
            cx.notify();
        },
    );
    MenuEntry::new(
        MenuItemSpec {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            icon: None,
            enabled,
            selected: false,
            indent: 0,
            tree: None,
            submenu: false,
            separator_before,
        },
        cx,
        move |row| {
            row.when(enabled, |row| row.on_click(listener))
                .into_any_element()
        },
    )
}

/// セッション状態の日本語ラベル。Debug 表記をUIへ出さない。
pub(super) fn status_label(status: types::terminal::TerminalStatus) -> &'static str {
    match status {
        types::terminal::TerminalStatus::Running => "実行中",
        types::terminal::TerminalStatus::Disconnected => "未接続",
        types::terminal::TerminalStatus::Exited => "終了",
        types::terminal::TerminalStatus::Failed => "失敗",
    }
}
