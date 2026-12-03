//! Terminal パネル内の右クリックメニュー宣言とコマンド実行。

use std::sync::OnceLock;

use client_ui_kit::components::{Menu, floating_tree, panel_menu_entries};
use protocol_types::extension_ui::{CommandId, MenuCondition, MenuItemDeclaration, PanelMenu};
use protocol_types::terminal::TerminalId;

use super::*;

pub(super) const MENU_ID: &str = "snowfairy.core.terminal.menu";

const NEW: &str = "snowfairy.core.terminal.new";
const PASTE: &str = "snowfairy.core.terminal.paste";
const CLAIM: &str = "snowfairy.core.terminal.claim";
const ZOOM_IN: &str = "snowfairy.core.terminal.zoom-in";
const ZOOM_OUT: &str = "snowfairy.core.terminal.zoom-out";
const ZOOM_RESET: &str = "snowfairy.core.terminal.zoom-reset";
const RELEASE: &str = "snowfairy.core.terminal.release";
const COPY: &str = "snowfairy.core.terminal.copy";
const DISCOVER: &str = "snowfairy.core.terminal.discover";
const TERMINATE: &str = "snowfairy.core.terminal.terminate";
const PROFILE_PREFIX: &str = "snowfairy.core.terminal.profile.";
const ATTACH_PREFIX: &str = "snowfairy.core.terminal.attach.";

const SESSION: &str = "terminal.session";
const SCREEN: &str = "terminal.screen";
const ROOT: &str = "terminal.root";

fn set_order(menu: &mut PanelMenu, command: &str, order: i32) {
    if let Some(item) = menu.items.iter_mut().find(|item| {
        item.command
            .as_ref()
            .is_some_and(|item_command| item_command.as_str() == command)
    }) {
        item.order = order;
    }
}

fn item(
    id: &str,
    label: &str,
    command: &str,
    order: i32,
    separator_before: bool,
    enabled: MenuCondition,
) -> MenuItemDeclaration {
    MenuItemDeclaration {
        id: id.into(),
        menu: MENU_ID.into(),
        label: label.into(),
        command: Some(CommandId::new(command)),
        order,
        separator_before,
        shortcut_hint: None,
        icon: None,
        indent: 0,
        selected: false,
        visibility: MenuCondition::always(),
        enabled,
    }
}

fn declaration() -> PanelMenu {
    PanelMenu::new(
        MENU_ID,
        vec![
            item(
                "snowfairy.core.terminal.menu.new",
                "新しいタブ",
                NEW,
                0,
                false,
                MenuCondition::always(),
            ),
            item(
                "snowfairy.core.terminal.menu.paste",
                "貼り付け",
                PASTE,
                20,
                false,
                MenuCondition::when(SESSION),
            ),
            item(
                "snowfairy.core.terminal.menu.claim",
                "画面サイズの優先権を取得",
                CLAIM,
                30,
                false,
                MenuCondition::when(SESSION),
            ),
            item(
                "snowfairy.core.terminal.menu.release",
                "画面サイズの優先権を手放す",
                RELEASE,
                40,
                false,
                MenuCondition::when(SESSION),
            ),
            item(
                "snowfairy.core.terminal.menu.copy",
                "画面をコピー",
                COPY,
                50,
                false,
                MenuCondition::when(SCREEN),
            ),
            item(
                "snowfairy.core.terminal.menu.zoom-in",
                "拡大",
                ZOOM_IN,
                55,
                true,
                MenuCondition::when(SCREEN),
            ),
            item(
                "snowfairy.core.terminal.menu.zoom-out",
                "縮小",
                ZOOM_OUT,
                56,
                false,
                MenuCondition::when(SCREEN),
            ),
            item(
                "snowfairy.core.terminal.menu.zoom-reset",
                "全体を表示",
                ZOOM_RESET,
                57,
                false,
                MenuCondition::when(SCREEN),
            ),
            item(
                "snowfairy.core.terminal.menu.discover",
                "Host の端末を探す",
                DISCOVER,
                60,
                true,
                MenuCondition::when(ROOT),
            ),
            item(
                "snowfairy.core.terminal.menu.terminate",
                "終了",
                TERMINATE,
                80,
                false,
                MenuCondition::when(SESSION),
            ),
        ],
    )
}

pub(super) fn menu() -> &'static PanelMenu {
    static MENU: OnceLock<PanelMenu> = OnceLock::new();
    MENU.get_or_init(declaration)
}

/// 宣言へ現在の profile・接続先を足した、1 回の描画分のメニュー。
pub(super) fn resolved(feature: &TerminalFeature) -> PanelMenu {
    let mut menu = menu().clone();
    let profile_count = feature.profiles.profiles.len() as i32;
    for (index, profile) in feature.profiles.profiles.iter().enumerate() {
        let key = format!("{PROFILE_PREFIX}{}", profile.id.as_str());
        menu.items.push(MenuItemDeclaration {
            id: format!("{MENU_ID}.profile.{}", profile.id.as_str()),
            menu: MENU_ID.into(),
            label: format!("{} を次のタブで開く", profile.name).into(),
            command: Some(CommandId::new(key)),
            order: 10 + index as i32,
            separator_before: false,
            shortcut_hint: None,
            icon: None,
            indent: 1,
            selected: feature.resolved_default_profile().as_ref() == Some(&profile.id),
            visibility: MenuCondition::always(),
            enabled: MenuCondition::always(),
        });
    }
    // 動的項目の件数で後続の固定項目をずらし、order の衝突を避ける。
    let fixed_base = 10 + profile_count;
    set_order(&mut menu, PASTE, fixed_base);
    set_order(&mut menu, CLAIM, fixed_base + 1);
    set_order(&mut menu, RELEASE, fixed_base + 2);
    set_order(&mut menu, COPY, fixed_base + 3);
    set_order(&mut menu, ZOOM_IN, fixed_base + 4);
    set_order(&mut menu, ZOOM_OUT, fixed_base + 5);
    set_order(&mut menu, ZOOM_RESET, fixed_base + 6);
    set_order(&mut menu, DISCOVER, fixed_base + 7);
    let attach_base = fixed_base + 8;
    for (index, terminal) in feature.discovered.iter().enumerate() {
        menu.items.push(MenuItemDeclaration {
            id: format!("{MENU_ID}.attach.{}", terminal.id.as_str()),
            menu: MENU_ID.into(),
            label: format!("接続: {} ({:?})", terminal.id.as_str(), terminal.status).into(),
            command: Some(CommandId::new(format!(
                "{ATTACH_PREFIX}{}",
                terminal.id.as_str()
            ))),
            order: attach_base + index as i32,
            separator_before: false,
            shortcut_hint: None,
            icon: None,
            indent: 1,
            selected: false,
            visibility: MenuCondition::always(),
            enabled: MenuCondition::always(),
        });
    }
    set_order(
        &mut menu,
        TERMINATE,
        attach_base + feature.discovered.len() as i32,
    );
    menu
}

impl TerminalFeature {
    pub(super) fn render_context_menu(
        &self,
        anchor: gpui::Point<gpui::Pixels>,
        _discovered: Vec<protocol_types::terminal::TerminalSnapshot>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let menu = resolved(self);
        let context = self.menu_context();
        let entries = panel_menu_entries(
            &menu,
            &context,
            |label| self.t(label.as_str()).into(),
            |this, command, window, cx| {
                this.select_menu_command(command.as_str(), window, cx);
            },
            cx,
        );
        floating_tree(anchor, point(px(0.0), px(0.0))).child(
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

    fn select_menu_command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        // 探索結果を同じメニューへ足すため、探索だけは開いたままにする。
        self.context_menu = (command == DISCOVER).then_some(());
        if let Some(profile) = command.strip_prefix(PROFILE_PREFIX) {
            self.default_profile = Some(protocol_types::terminal::TerminalProfileId::new(profile));
            self.request_new_tab(cx);
            client_ui_kit::gpui_compat::focus(window, &self.focus, cx);
            cx.notify();
            return;
        }
        if let Some(terminal) = command.strip_prefix(ATTACH_PREFIX) {
            self.attach(TerminalId::new(terminal), cx);
            client_ui_kit::gpui_compat::focus(window, &self.focus, cx);
            cx.notify();
            return;
        }
        match command {
            NEW => {
                self.request_new_tab(cx);
                client_ui_kit::gpui_compat::focus(window, &self.focus, cx);
            }
            PASTE => {
                self.send_clipboard(cx);
                client_ui_kit::gpui_compat::focus(window, &self.focus, cx);
            }
            CLAIM => self.claim(cx),
            RELEASE => self.release(cx),
            ZOOM_IN => self.zoom_in(cx),
            ZOOM_OUT => self.zoom_out(cx),
            ZOOM_RESET => self.zoom_reset(cx),
            COPY => {
                if let Some(screen) = self.active_screen() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(screen.plain_text()));
                }
            }
            DISCOVER => self.discover(cx),
            TERMINATE => self.confirm_terminate(cx),
            _ => {}
        }
        cx.notify();
    }
}
