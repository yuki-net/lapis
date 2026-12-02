//! メニュー宣言。

use types::extension_ui::MenuItemDeclaration;

use crate::HeaderMenuSection;

pub struct BuiltinMenu {
    pub id: HeaderMenuSection,
    pub label: &'static str,
    pub icon: &'static str,
    pub order: i32,
}

pub const BUILTIN_MENUS: &[BuiltinMenu] = &[
    BuiltinMenu {
        id: HeaderMenuSection::File,
        label: "menu.file",
        icon: "files",
        order: 0,
    },
    BuiltinMenu {
        id: HeaderMenuSection::Edit,
        label: "menu.edit",
        icon: "pencil",
        order: 1,
    },
    BuiltinMenu {
        id: HeaderMenuSection::View,
        label: "menu.view",
        icon: "panel",
        order: 2,
    },
    BuiltinMenu {
        id: HeaderMenuSection::Window,
        label: "menu.window",
        icon: "square",
        order: 3,
    },
    BuiltinMenu {
        id: HeaderMenuSection::Help,
        label: "menu.help",
        icon: "help",
        order: 4,
    },
];

pub fn menu(id: HeaderMenuSection) -> Option<&'static BuiltinMenu> {
    BUILTIN_MENUS.iter().find(|menu| menu.id == id)
}

/// メニュー項目。`command` が無い項目は無効表示にする。
pub struct BuiltinMenuItem {
    pub id: &'static str,
    pub menu: HeaderMenuSection,
    pub label: &'static str,
    pub command: Option<&'static str>,
    pub order: i32,
    pub separator_before: bool,
    /// Keymap に Binding が無い表示専用ショートカット。
    pub shortcut_hint: Option<&'static str>,
}

impl BuiltinMenuItem {
    pub fn declaration(&self) -> MenuItemDeclaration {
        MenuItemDeclaration {
            id: self.id.into(),
            menu: menu_name(self.menu).into(),
            label: self.label.into(),
            command: self.command.map(Into::into),
            order: self.order,
            separator_before: self.separator_before,
        }
    }
}

pub fn menu_name(menu: HeaderMenuSection) -> &'static str {
    match menu {
        HeaderMenuSection::File => "file",
        HeaderMenuSection::Edit => "edit",
        HeaderMenuSection::View => "view",
        HeaderMenuSection::Window => "window",
        HeaderMenuSection::Help => "help",
    }
}

macro_rules! item {
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal) => {
        BuiltinMenuItem {
            id: $id,
            menu: HeaderMenuSection::$menu,
            label: $label,
            command: $command,
            order: $order,
            separator_before: false,
            shortcut_hint: None,
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, sep) => {
        BuiltinMenuItem {
            separator_before: true,
            ..item!($id, $menu, $label, $command, $order)
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, hint $hint:literal) => {
        BuiltinMenuItem {
            shortcut_hint: Some($hint),
            ..item!($id, $menu, $label, $command, $order)
        }
    };
}

pub const MENU_ITEMS: &[BuiltinMenuItem] = &[
    item!(
        "save",
        File,
        "menu.file.save",
        Some(crate::ids::COMMAND_SAVE_DOCUMENT),
        0
    ),
    item!(
        "save-as",
        File,
        "menu.file.save-as",
        Some(crate::ids::COMMAND_SAVE_AS),
        1
    ),
    item!(
        "new-file",
        File,
        "menu.file.new-file",
        Some(crate::ids::COMMAND_NEW_DOCUMENT),
        2,
        sep
    ),
    item!(
        "new-folder",
        File,
        "menu.file.new-folder",
        Some(crate::ids::COMMAND_NEW_FOLDER),
        3
    ),
    item!(
        "new-window",
        File,
        "menu.file.new-window",
        Some(crate::ids::COMMAND_NEW_WINDOW),
        4
    ),
    item!(
        "open-project",
        File,
        "menu.file.open-project",
        Some(crate::ids::COMMAND_OPEN_WORKSPACE),
        5,
        sep
    ),
    item!(
        "open-file",
        File,
        "menu.file.open-file",
        Some(crate::ids::COMMAND_OPEN_DOCUMENT),
        6
    ),
    item!("open-recent", File, "menu.file.open-recent", None, 7),
    item!(
        "connect-host",
        File,
        "menu.file.connect-host",
        Some(crate::ids::COMMAND_CONNECT_HOST),
        8,
        sep
    ),
    item!(
        "close-project",
        File,
        "menu.file.close-project",
        Some(crate::ids::COMMAND_CLOSE_PROJECT),
        9,
        sep
    ),
    item!(
        "close-window",
        File,
        "menu.file.close-window",
        Some(crate::ids::COMMAND_CLOSE_WINDOW),
        10
    ),
    item!(
        "undo",
        Edit,
        "menu.edit.undo",
        Some(crate::ids::COMMAND_UNDO),
        0
    ),
    item!(
        "redo",
        Edit,
        "menu.edit.redo",
        Some(crate::ids::COMMAND_REDO),
        1
    ),
    item!(
        "cut",
        Edit,
        "menu.edit.cut",
        Some(crate::ids::COMMAND_CUT),
        2,
        sep
    ),
    item!(
        "copy",
        Edit,
        "menu.edit.copy",
        Some(crate::ids::COMMAND_COPY),
        3
    ),
    item!(
        "paste",
        Edit,
        "menu.edit.paste",
        Some(crate::ids::COMMAND_PASTE),
        4
    ),
    item!(
        "toggle-left-zone",
        View,
        "menu.view.left-panel",
        Some(crate::ids::COMMAND_TOGGLE_LEFT_ZONE),
        0
    ),
    item!(
        "toggle-bottom-zone",
        View,
        "menu.view.bottom-panel",
        Some(crate::ids::COMMAND_TOGGLE_BOTTOM_ZONE),
        1
    ),
    item!(
        "toggle-right-zone",
        View,
        "menu.view.right-panel",
        Some(crate::ids::COMMAND_TOGGLE_RIGHT_ZONE),
        2
    ),
    item!(
        "panel-controls",
        View,
        "menu.view.panel-controls",
        Some(crate::ids::COMMAND_TOGGLE_PANEL_CONTROLS),
        3
    ),
    item!(
        "command-palette",
        View,
        "menu.view.command-palette",
        None,
        4,
        sep
    ),
    item!(
        "new-window",
        Window,
        "menu.window.new-window",
        Some(crate::ids::COMMAND_NEW_WINDOW),
        0
    ),
    item!(
        "close-window",
        Window,
        "menu.window.close-window",
        Some(crate::ids::COMMAND_CLOSE_WINDOW),
        1
    ),
    item!(
        "switch-window",
        Window,
        "menu.window.switch-window",
        None,
        2,
        sep
    ),
    item!(
        "toggle-devtool",
        Help,
        "menu.help.toggle-devtool",
        Some(crate::ids::COMMAND_TOGGLE_DEVTOOL),
        0
    ),
    item!(
        "keyboard-shortcuts",
        Help,
        "menu.help.shortcuts",
        None,
        1,
        sep
    ),
    item!("documentation", Help, "menu.help.documentation", None, 2),
    item!("about", Help, "menu.help.about", None, 3),
];

pub fn menu_items(menu: HeaderMenuSection) -> Vec<&'static BuiltinMenuItem> {
    let mut items = MENU_ITEMS
        .iter()
        .filter(|item| item.menu == menu)
        .collect::<Vec<_>>();
    items.sort_by_key(|item| item.order);
    items
}

/// 設定メニューの項目。無効項目は将来の入口として残す。
pub struct BuiltinSettingsItem {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub enabled: bool,
    pub command: Option<&'static str>,
}

pub const SETTINGS_MENU_ITEMS: &[BuiltinSettingsItem] = &[
    BuiltinSettingsItem {
        id: "settings-menu-settings",
        label: "settings.title",
        icon: "settings",
        enabled: true,
        command: Some(crate::ids::COMMAND_OPEN_SETTINGS_PAGE),
    },
    BuiltinSettingsItem {
        id: "settings-menu-keymap",
        label: "settings.menu.keymap",
        icon: "keyboard",
        enabled: false,
        command: None,
    },
    BuiltinSettingsItem {
        id: "settings-menu-plugins",
        label: "settings.menu.plugins",
        icon: "plug",
        enabled: false,
        command: None,
    },
];
