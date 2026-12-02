//! 上バー項目の宣言。

use types::extension_ui::{
    ChromeItemDeclaration, ChromeItemVisibility, ChromeRegion, ChromeSurface,
};

pub struct BuiltinChromeItem {
    pub id: &'static str,
    pub command: &'static str,
    pub surface: ChromeSurface,
    pub region: ChromeRegion,
    pub order: i32,
    pub visibility: ChromeItemVisibility,
}

impl BuiltinChromeItem {
    pub fn declaration(&self) -> ChromeItemDeclaration {
        ChromeItemDeclaration {
            id: self.id.into(),
            command: self.command.into(),
            surface: self.surface,
            region: self.region,
            order: self.order,
            visibility: self.visibility,
        }
    }
}

const fn bar(
    id: &'static str,
    command: &'static str,
    region: ChromeRegion,
    order: i32,
    visibility: ChromeItemVisibility,
) -> BuiltinChromeItem {
    BuiltinChromeItem {
        id,
        command,
        surface: ChromeSurface::TopBar,
        region,
        order,
        visibility,
    }
}

pub const TOP_BAR_ITEMS: &[BuiltinChromeItem] = &[
    bar(
        "header-menu",
        crate::ids::COMMAND_OPEN_HEADER_MENU,
        ChromeRegion::Start,
        10,
        ChromeItemVisibility::Always,
    ),
    bar(
        "toggle-left-zone",
        crate::ids::COMMAND_TOGGLE_LEFT_ZONE,
        ChromeRegion::Start,
        20,
        ChromeItemVisibility::PanelControls,
    ),
    bar(
        "toggle-bottom-zone",
        crate::ids::COMMAND_TOGGLE_BOTTOM_ZONE,
        ChromeRegion::Start,
        21,
        ChromeItemVisibility::PanelControls,
    ),
    bar(
        "toggle-right-zone",
        crate::ids::COMMAND_TOGGLE_RIGHT_ZONE,
        ChromeRegion::Start,
        22,
        ChromeItemVisibility::PanelControls,
    ),
    bar(
        "open-search",
        crate::ids::COMMAND_OPEN_QUICK_SEARCH,
        ChromeRegion::End,
        40,
        ChromeItemVisibility::Always,
    ),
    bar(
        "open-notifications",
        crate::ids::COMMAND_OPEN_NOTIFICATIONS,
        ChromeRegion::End,
        41,
        ChromeItemVisibility::Always,
    ),
    bar(
        "open-settings-menu",
        crate::ids::COMMAND_OPEN_SETTINGS_MENU,
        ChromeRegion::End,
        42,
        ChromeItemVisibility::Always,
    ),
];

/// 描画順。利用者順があれば先に並べ、宣言に無い ID は無視する。
pub fn top_bar_items(
    region: ChromeRegion,
    order: &[types::extension_ui::CommandId],
) -> Vec<&'static BuiltinChromeItem> {
    let mut items = TOP_BAR_ITEMS
        .iter()
        .filter(|item| item.surface == ChromeSurface::TopBar && item.region == region)
        .collect::<Vec<_>>();
    items.sort_by_key(|item| {
        (
            order
                .iter()
                .position(|command| command.as_str() == item.command)
                .unwrap_or(usize::MAX),
            item.order,
        )
    });
    items
}
