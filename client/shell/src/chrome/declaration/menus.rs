//! メニュー宣言。

use protocol_types::extension_ui::{MenuDeclaration, MenuItemDeclaration};

use crate::HeaderMenuSection;

pub struct BuiltinMenu {
    pub id: HeaderMenuSection,
    pub label: &'static str,
    pub icon: &'static str,
    pub order: i32,
}

impl BuiltinMenu {
    pub fn declaration(&self) -> MenuDeclaration {
        MenuDeclaration {
            id: menu_name(self.id).into(),
            label: self.label.into(),
            icon: self.icon.into(),
            order: self.order,
        }
    }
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

/// メニューのショートカット表示元。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuShortcut {
    /// Keymap の解決結果を使う。
    Keymap,
    /// Keymap に Binding が無い従来の表示値を維持する。
    Hint(&'static str),
    /// ショートカットを表示しない。
    None,
}

/// メニュー項目。`command` が無い項目は無効表示にする。
pub struct BuiltinMenuItem {
    pub id: &'static str,
    pub menu: HeaderMenuSection,
    pub label: &'static str,
    pub command: Option<&'static str>,
    pub order: i32,
    pub separator_before: bool,
    pub shortcut: MenuShortcut,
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
            shortcut_hint: match self.shortcut {
                MenuShortcut::Hint(hint) => Some(hint.into()),
                MenuShortcut::Keymap | MenuShortcut::None => None,
            },
            icon: None,
            indent: 0,
            selected: false,
            visibility: Default::default(),
            enabled: Default::default(),
        }
    }
}

pub fn menu_section(id: &str) -> Option<HeaderMenuSection> {
    match id {
        "file" => Some(HeaderMenuSection::File),
        "edit" => Some(HeaderMenuSection::Edit),
        "view" => Some(HeaderMenuSection::View),
        "window" => Some(HeaderMenuSection::Window),
        "help" => Some(HeaderMenuSection::Help),
        _ => None,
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
            shortcut: MenuShortcut::Keymap,
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, sep) => {
        BuiltinMenuItem {
            separator_before: true,
            ..item!($id, $menu, $label, $command, $order)
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, none) => {
        BuiltinMenuItem {
            shortcut: MenuShortcut::None,
            ..item!($id, $menu, $label, $command, $order)
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, hint $hint:literal) => {
        BuiltinMenuItem {
            shortcut: MenuShortcut::Hint($hint),
            ..item!($id, $menu, $label, $command, $order)
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, sep none) => {
        BuiltinMenuItem {
            separator_before: true,
            ..item!($id, $menu, $label, $command, $order, none)
        }
    };
    ($id:literal, $menu:ident, $label:literal, $command:expr, $order:literal, sep hint $hint:literal) => {
        BuiltinMenuItem {
            separator_before: true,
            ..item!($id, $menu, $label, $command, $order, hint $hint)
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
        3,
        none
    ),
    item!(
        "new-window",
        File,
        "menu.file.new-window",
        Some(crate::ids::COMMAND_NEW_WINDOW),
        4,
        hint "Ctrl+Shift+N"
    ),
    item!(
        "open-project",
        File,
        "menu.file.open-project",
        Some(crate::ids::COMMAND_OPEN_WORKSPACE),
        5,
        sep hint "Ctrl+O"
    ),
    item!(
        "open-file",
        File,
        "menu.file.open-file",
        Some(crate::ids::COMMAND_OPEN_DOCUMENT),
        6,
        none
    ),
    item!("open-recent", File, "menu.file.open-recent", None, 7, none),
    item!(
        "connect-host",
        File,
        "menu.file.connect-host",
        Some(crate::ids::COMMAND_CONNECT_HOST),
        8,
        sep none
    ),
    item!(
        "close-project",
        File,
        "menu.file.close-project",
        Some(crate::ids::COMMAND_CLOSE_PROJECT),
        9,
        sep none
    ),
    item!(
        "close-window",
        File,
        "menu.file.close-window",
        Some(crate::ids::COMMAND_CLOSE_WINDOW),
        10,
        hint "Ctrl+Shift+F4"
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
        sep hint "Ctrl+X"
    ),
    item!(
        "copy",
        Edit,
        "menu.edit.copy",
        Some(crate::ids::COMMAND_COPY),
        3,
        hint "Ctrl+C"
    ),
    item!(
        "paste",
        Edit,
        "menu.edit.paste",
        Some(crate::ids::COMMAND_PASTE),
        4,
        hint "Ctrl+V"
    ),
    item!(
        "toggle-left-zone",
        View,
        "menu.view.left-panel",
        Some(crate::ids::COMMAND_TOGGLE_LEFT_ZONE),
        0,
        none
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
        2,
        none
    ),
    item!(
        "panel-controls",
        View,
        "menu.view.panel-controls",
        Some(crate::ids::COMMAND_TOGGLE_PANEL_CONTROLS),
        3,
        none
    ),
    item!(
        "command-palette",
        View,
        "menu.view.command-palette",
        None,
        4,
        sep none
    ),
    item!(
        "customize-chrome",
        View,
        "menu.view.customize",
        Some(crate::ids::COMMAND_CUSTOMIZE_CHROME),
        5,
        sep none
    ),
    item!(
        "cycle-tab-display",
        View,
        "menu.view.tab-display",
        Some(crate::ids::COMMAND_CYCLE_TAB_DISPLAY),
        6
    ),
    item!(
        "toggle-sidebar-columns",
        View,
        "menu.view.sidebar-columns",
        Some(crate::ids::COMMAND_TOGGLE_SIDEBAR_COLUMNS),
        7,
        none
    ),
    item!(
        "new-window",
        Window,
        "menu.window.new-window",
        Some(crate::ids::COMMAND_NEW_WINDOW),
        0,
        hint "Ctrl+Shift+N"
    ),
    item!(
        "close-window",
        Window,
        "menu.window.close-window",
        Some(crate::ids::COMMAND_CLOSE_WINDOW),
        1,
        hint "Ctrl+Shift+F4"
    ),
    item!(
        "switch-window",
        Window,
        "menu.window.switch-window",
        None,
        2,
        sep none
    ),
    item!(
        "toggle-devtool",
        Help,
        "menu.help.toggle-devtool",
        Some(crate::ids::COMMAND_TOGGLE_DEVTOOL),
        0,
        hint "F12"
    ),
    item!(
        "keyboard-shortcuts",
        Help,
        "menu.help.shortcuts",
        None,
        1,
        sep none
    ),
    item!(
        "documentation",
        Help,
        "menu.help.documentation",
        None,
        2,
        none
    ),
    item!("about", Help, "menu.help.about", None, 3, none),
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
