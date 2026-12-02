//! コア機能が持つパネル外 UI の宣言。
//!
//! ラベル・必須アイコン・推奨位置・既定ショートカットをここに集約する。
//! 描画側と Keymap はこの表を読み、同じコマンドを別々に定義しない。

use types::extension_ui::{ChromeItemDeclaration, MenuDeclaration, MenuItemDeclaration};
use types::extension_ui::{CommandDeclaration, StaticChrome};

mod bar;
mod menus;
mod registry;
mod tab_context;

pub use bar::{BuiltinChromeItem, TOP_BAR_ITEMS, top_bar_items};
pub use menus::{
    BUILTIN_MENUS, BuiltinMenu, BuiltinMenuItem, BuiltinSettingsItem, MENU_ITEMS, MenuShortcut,
    SETTINGS_MENU_ITEMS, menu, menu_items, menu_name, menu_section,
};
pub use registry::ChromeRegistry;
pub use tab_context::{
    TAB_CONTEXT_ITEMS, TabContextAction, TabContextEnabled, TabContextItem, TabContextVisibility,
};
pub use types::extension_ui::CORE_OWNER;
/// コアコマンドの静的宣言。`shortcuts` は既定 Keymap の正本になる。
#[derive(Clone, Copy, Debug)]
pub struct BuiltinCommand {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub category: Option<&'static str>,
    pub order: i32,
    pub shortcuts: &'static [&'static str],
    pub palette: bool,
    pub invoke: bool,
}

impl BuiltinCommand {
    pub fn declaration(self) -> CommandDeclaration {
        let mut declaration = CommandDeclaration::new(self.id, self.label, self.icon, self.order);
        declaration.shortcuts = self
            .shortcuts
            .iter()
            .map(|shortcut| shortcut.to_string())
            .collect();
        declaration.category = self.category.map(Into::into);
        declaration.palette = self.palette;
        declaration.invoke = self.invoke;
        declaration
    }
}

const fn command(
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    order: i32,
    shortcuts: &'static [&'static str],
) -> BuiltinCommand {
    BuiltinCommand {
        id,
        label,
        icon,
        category: None,
        order,
        shortcuts,
        palette: false,
        invoke: false,
    }
}

const fn palette(mut command: BuiltinCommand) -> BuiltinCommand {
    command.palette = true;
    command
}

const fn invoke(mut command: BuiltinCommand) -> BuiltinCommand {
    command.invoke = true;
    command
}

pub const BUILTIN_COMMANDS: &[BuiltinCommand] = &[
    palette(command(
        crate::ids::COMMAND_NEW_DOCUMENT,
        "command.new-document",
        "new-file",
        10,
        &["ctrl-n", "cmd-n"],
    )),
    palette(command(
        crate::ids::COMMAND_OPEN_DOCUMENT,
        "command.open-document",
        "files",
        19,
        &["ctrl-o", "cmd-o"],
    )),
    palette(command(
        crate::ids::COMMAND_SAVE_DOCUMENT,
        "command.save-document",
        "save",
        30,
        &["ctrl-s", "cmd-s"],
    )),
    command(
        crate::ids::COMMAND_SAVE_AS,
        "command.save-as",
        "save",
        13,
        &["ctrl-shift-s"],
    ),
    command(
        crate::ids::COMMAND_UNDO,
        "command.undo",
        "undo",
        14,
        &["ctrl-z", "cmd-z"],
    ),
    command(
        crate::ids::COMMAND_REDO,
        "command.redo",
        "redo",
        15,
        &["ctrl-y", "cmd-shift-z"],
    ),
    command(
        crate::ids::COMMAND_FIND,
        "command.find",
        "search",
        16,
        &["ctrl-f", "cmd-f"],
    ),
    command(
        crate::ids::COMMAND_FIND_WORKSPACE,
        "command.find-workspace",
        "search",
        17,
        &["ctrl-shift-f"],
    ),
    command(
        crate::ids::COMMAND_FIND_NEXT,
        "command.find-next",
        "search",
        18,
        &["f3", "cmd-g"],
    ),
    command(
        crate::ids::COMMAND_SHOW_COMMANDS,
        "command.show-commands",
        "search",
        19,
        &["ctrl-shift-k", "cmd-shift-k"],
    ),
    command(
        crate::ids::COMMAND_QUIT,
        "command.quit",
        "x",
        20,
        &["ctrl-q", "cmd-q"],
    ),
    palette(command(
        crate::ids::COMMAND_TOGGLE_PREVIEW,
        "command.toggle-preview",
        "preview",
        40,
        &["ctrl-alt-p"],
    )),
    palette(command(
        crate::ids::COMMAND_TOGGLE_BOTTOM_ZONE,
        "command.toggle-bottom-zone",
        "panel",
        50,
        &["ctrl-j"],
    )),
    palette(command(
        crate::ids::COMMAND_TOGGLE_LEFT_ZONE,
        "command.toggle-left-zone",
        "panel",
        51,
        &["ctrl-alt-l"],
    )),
    palette(command(
        crate::ids::COMMAND_TOGGLE_RIGHT_ZONE,
        "command.toggle-right-zone",
        "panel",
        52,
        &["ctrl-alt-r"],
    )),
    palette(invoke(command(
        crate::ids::COMMAND_TOGGLE_PANEL_CONTROLS,
        "command.toggle-panel-controls",
        "panel",
        40,
        &[],
    ))),
    palette(invoke(command(
        crate::ids::COMMAND_BIND_VIEW_SHARED,
        "command.bind-view-shared",
        "panel",
        41,
        &[],
    ))),
    palette(invoke(command(
        crate::ids::COMMAND_ACCEPT_REMOTE_WORKBENCH,
        "command.accept-remote-workbench",
        "panel",
        42,
        &[],
    ))),
    palette(invoke(command(
        crate::ids::COMMAND_RETRY_LOCAL_WORKBENCH,
        "command.retry-local-workbench",
        "panel",
        43,
        &[],
    ))),
    palette(invoke(command(
        crate::ids::COMMAND_TOGGLE_TOP_BAR,
        "command.toggle-top-bar",
        "panel",
        60,
        &[],
    ))),
    palette(invoke(command(
        crate::ids::COMMAND_TOGGLE_BOTTOM_BAR,
        "command.toggle-bottom-bar",
        "panel",
        61,
        &[],
    ))),
    palette(invoke(command(
        crate::ids::COMMAND_OPEN_WORKSPACE,
        "command.open-workspace",
        "files",
        20,
        &[],
    ))),
    invoke(command(
        crate::ids::COMMAND_NEW_FOLDER,
        "command.new-folder",
        "new-folder",
        31,
        &[],
    )),
    invoke(command(
        crate::ids::COMMAND_NEW_WINDOW,
        "command.new-window",
        "new-window",
        32,
        &[],
    )),
    invoke(command(
        crate::ids::COMMAND_CONNECT_HOST,
        "command.connect-host",
        "plug",
        33,
        &[],
    )),
    invoke(command(
        crate::ids::COMMAND_CLOSE_PROJECT,
        "command.close-project",
        "close",
        34,
        &[],
    )),
    invoke(command(
        crate::ids::COMMAND_CLOSE_WINDOW,
        "command.close-window",
        "close",
        35,
        &[],
    )),
    command(crate::ids::COMMAND_CUT, "command.cut", "cut", 22, &[]),
    command(crate::ids::COMMAND_COPY, "command.copy", "copy", 23, &[]),
    command(crate::ids::COMMAND_PASTE, "command.paste", "paste", 24, &[]),
    invoke(command(
        crate::ids::COMMAND_OPEN_HEADER_MENU,
        "command.open-header-menu",
        "menu",
        1,
        &[],
    )),
    invoke(command(
        crate::ids::COMMAND_OPEN_SETTINGS_MENU,
        "command.open-settings-menu",
        "settings",
        2,
        &[],
    )),
    command(
        crate::ids::COMMAND_OPEN_SETTINGS_PAGE,
        "settings.title",
        "settings",
        37,
        &[],
    ),
    command(
        crate::ids::COMMAND_OPEN_QUICK_SEARCH,
        "command.open-quick-search",
        "search",
        3,
        &[],
    ),
    command(
        crate::ids::COMMAND_OPEN_NOTIFICATIONS,
        "command.open-notifications",
        "bell",
        4,
        &[],
    ),
    command(
        crate::ids::COMMAND_START_TERMINAL,
        "command.start-terminal",
        "terminal",
        36,
        &[],
    ),
    #[cfg(debug_assertions)]
    palette(invoke(command(
        crate::ids::COMMAND_TOGGLE_DEVTOOL,
        "command.dev.toggle-devtool",
        "search",
        900,
        &[],
    ))),
    // Release では開発用機能を出さないが、Help メニューの項目は従来どおり残す。
    #[cfg(not(debug_assertions))]
    invoke(command(
        crate::ids::COMMAND_TOGGLE_DEVTOOL,
        "menu.help.toggle-devtool",
        "search",
        900,
        &[],
    )),
];

/// 組み込み機能の宣言を、外部拡張と同じ公開型へ変換する。
///
/// コアの表をここで一度だけ `StaticChrome` にし、描画側は
/// [`ChromeRegistry`] を通して読む。組み込み専用の別経路を増やさない。
pub fn builtin_chrome() -> &'static StaticChrome {
    static CHROME: std::sync::OnceLock<StaticChrome> = std::sync::OnceLock::new();
    CHROME.get_or_init(|| StaticChrome {
        schema: 1,
        commands: BUILTIN_COMMANDS
            .iter()
            .map(|command| command.declaration())
            .collect(),
        items: TOP_BAR_ITEMS
            .iter()
            .map(|item| item.declaration())
            .collect::<Vec<ChromeItemDeclaration>>(),
        menus: BUILTIN_MENUS
            .iter()
            .map(|menu| menu.declaration())
            .collect::<Vec<MenuDeclaration>>(),
        menu_items: MENU_ITEMS
            .iter()
            .map(|item| item.declaration())
            .collect::<Vec<MenuItemDeclaration>>(),
    })
}

pub fn find_command(id: &str) -> Option<&'static BuiltinCommand> {
    BUILTIN_COMMANDS.iter().find(|command| command.id == id)
}

pub fn command_declaration(id: &str) -> Option<CommandDeclaration> {
    find_command(id).map(|command| command.declaration())
}

pub fn is_invoke_command(id: &str) -> bool {
    find_command(id).is_some_and(|command| command.invoke)
}

pub fn default_shortcuts(id: &str) -> &'static [&'static str] {
    find_command(id).map_or(&[], |command| command.shortcuts)
}

/// 宣言の検証。ID 重複・参照切れ・空アイコンを登録時に拒否する。
pub fn validate() -> Result<(), String> {
    builtin_chrome().validate(CORE_OWNER)?;
    let mut command_ids = std::collections::HashSet::new();
    for command in BUILTIN_COMMANDS {
        command.declaration().validate()?;
        if !command_ids.insert(command.id) {
            return Err(format!("コマンド ID が重複しています: {}", command.id));
        }
    }
    let menus = BUILTIN_MENUS
        .iter()
        .map(|menu| menu.id)
        .collect::<std::collections::HashSet<_>>();
    if BUILTIN_MENUS.len() != menus.len() {
        return Err("メニュー ID が重複しています".into());
    }
    for item in MENU_ITEMS {
        if !menus.contains(&item.menu) {
            return Err(format!("メニュー宣言がありません: {}", item.id));
        }
        if let Some(command) = item.command
            && find_command(command).is_none()
        {
            return Err(format!("メニュー項目のコマンドがありません: {command}"));
        }
    }
    for item in TOP_BAR_ITEMS {
        if command_declaration(item.command).is_none() {
            return Err(format!("バー項目のコマンドがありません: {}", item.command));
        }
    }
    for item in SETTINGS_MENU_ITEMS {
        if item.enabled
            && item
                .command
                .is_none_or(|command| command_declaration(command).is_none())
        {
            return Err(format!("設定メニューのコマンドがありません: {}", item.id));
        }
    }
    let mut tab_ids = std::collections::HashSet::new();
    for item in TAB_CONTEXT_ITEMS {
        if !tab_ids.insert(item.id) {
            return Err(format!("タブメニュー ID が重複しています: {}", item.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_declarations_are_consistent() {
        validate().expect("組み込み宣言は整合している");
    }

    #[test]
    fn every_menu_item_has_a_command_or_is_an_explicit_placeholder() {
        for item in MENU_ITEMS {
            assert!(!item.id.is_empty());
            assert!(!item.label.is_empty());
            if item.command.is_none() {
                assert!(
                    matches!(
                        item.id,
                        "open-recent"
                            | "command-palette"
                            | "switch-window"
                            | "keyboard-shortcuts"
                            | "documentation"
                            | "about"
                    ),
                    "{}",
                    item.id
                );
            }
        }
    }

    #[test]
    fn zone_toggle_commands_resolve_to_the_panel_icon() {
        for id in [
            crate::ids::COMMAND_TOGGLE_LEFT_ZONE,
            crate::ids::COMMAND_TOGGLE_BOTTOM_ZONE,
            crate::ids::COMMAND_TOGGLE_RIGHT_ZONE,
        ] {
            let icon = find_command(id).unwrap().icon;
            assert_eq!(
                ui_kit::components::IconName::for_tool(icon),
                ui_kit::components::IconName::PanelLeft,
                "{id}"
            );
        }
    }

    #[test]
    fn command_shortcuts_are_unique_per_command_and_keep_declared_order() {
        let save = find_command(crate::ids::COMMAND_SAVE_DOCUMENT).unwrap();
        assert_eq!(save.shortcuts, ["ctrl-s", "cmd-s"]);
        let redo = find_command(crate::ids::COMMAND_REDO).unwrap();
        assert_eq!(redo.shortcuts, ["ctrl-y", "cmd-shift-z"]);
    }
}
