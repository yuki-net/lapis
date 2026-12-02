//! タブ右クリックメニューの宣言。

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabContextAction {
    Close,
    CloseOthers,
    CloseAll,
    SplitHorizontal,
    SplitVertical,
    Pin,
    /// パネル外バーのカスタマイズ画面を開く。
    Customize,
    /// 登録済みコマンドへ結び付けたカスタムショートカットを作る。
    CustomShortcut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabContextEnabled {
    Always,
    WhenUnpinned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabContextVisibility {
    Always,
    WhenPinned,
    WhenUnpinned,
}

pub struct TabContextItem {
    pub id: &'static str,
    pub label: &'static str,
    pub action: Option<TabContextAction>,
    pub enabled: TabContextEnabled,
    pub visible: TabContextVisibility,
    pub separator_before: bool,
}

const fn tab_item(
    id: &'static str,
    label: &'static str,
    action: Option<TabContextAction>,
    enabled: TabContextEnabled,
    visible: TabContextVisibility,
    separator_before: bool,
) -> TabContextItem {
    TabContextItem {
        id,
        label,
        action,
        enabled,
        visible,
        separator_before,
    }
}

pub const TAB_CONTEXT_ITEMS: &[TabContextItem] = &[
    tab_item(
        "tab.context.close",
        "tab.context.close",
        Some(TabContextAction::Close),
        TabContextEnabled::WhenUnpinned,
        TabContextVisibility::Always,
        false,
    ),
    tab_item(
        "tab.context.close-others",
        "tab.context.close-others",
        Some(TabContextAction::CloseOthers),
        TabContextEnabled::Always,
        TabContextVisibility::Always,
        false,
    ),
    tab_item(
        "tab.context.close-all",
        "tab.context.close-all",
        Some(TabContextAction::CloseAll),
        TabContextEnabled::Always,
        TabContextVisibility::Always,
        false,
    ),
    tab_item(
        "tab.context.split-horizontal",
        "tab.context.split-horizontal",
        Some(TabContextAction::SplitHorizontal),
        TabContextEnabled::Always,
        TabContextVisibility::Always,
        true,
    ),
    tab_item(
        "tab.context.split-vertical",
        "tab.context.split-vertical",
        Some(TabContextAction::SplitVertical),
        TabContextEnabled::Always,
        TabContextVisibility::Always,
        false,
    ),
    tab_item(
        "tab.context.pin",
        "tab.context.pin",
        Some(TabContextAction::Pin),
        TabContextEnabled::Always,
        TabContextVisibility::WhenUnpinned,
        true,
    ),
    tab_item(
        "tab.context.unpin",
        "tab.context.unpin",
        Some(TabContextAction::Pin),
        TabContextEnabled::Always,
        TabContextVisibility::WhenPinned,
        true,
    ),
    tab_item(
        "tab.context.customize",
        "tab.context.customize",
        Some(TabContextAction::Customize),
        TabContextEnabled::Always,
        TabContextVisibility::Always,
        true,
    ),
    tab_item(
        "tab.context.custom-shortcut",
        "tab.context.custom-shortcut",
        Some(TabContextAction::CustomShortcut),
        TabContextEnabled::Always,
        TabContextVisibility::Always,
        false,
    ),
];
