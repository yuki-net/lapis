//! パネル外バー項目の宣言。

use protocol_types::extension_ui::{
    ChromeItemDeclaration, ChromeItemVisibility, ChromeRegion, ChromeSlotSource, ChromeSurface,
    ChromeWidget,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuiltinChromeSource {
    Command(&'static str),
    Widget(ChromeWidget),
}

pub struct BuiltinChromeItem {
    pub id: &'static str,
    pub source: BuiltinChromeSource,
    pub surface: ChromeSurface,
    pub region: ChromeRegion,
    pub order: i32,
    pub visibility: ChromeItemVisibility,
}

impl BuiltinChromeItem {
    pub fn declaration(&self) -> ChromeItemDeclaration {
        ChromeItemDeclaration {
            id: self.id.into(),
            source: self.source.declared(),
            surface: self.surface,
            region: self.region,
            order: self.order,
            visibility: self.visibility,
        }
    }
}

impl BuiltinChromeSource {
    pub fn declared(self) -> ChromeSlotSource {
        match self {
            Self::Command(command) => ChromeSlotSource::Command(command.into()),
            Self::Widget(widget) => ChromeSlotSource::Widget(widget),
        }
    }
}

const fn command(
    id: &'static str,
    command: &'static str,
    region: ChromeRegion,
    order: i32,
    visibility: ChromeItemVisibility,
) -> BuiltinChromeItem {
    BuiltinChromeItem {
        id,
        source: BuiltinChromeSource::Command(command),
        surface: ChromeSurface::TopBar,
        region,
        order,
        visibility,
    }
}

const fn widget(
    id: &'static str,
    widget: ChromeWidget,
    region: ChromeRegion,
    order: i32,
) -> BuiltinChromeItem {
    BuiltinChromeItem {
        id,
        source: BuiltinChromeSource::Widget(widget),
        surface: ChromeSurface::BottomBar,
        region,
        order,
        visibility: ChromeItemVisibility::Always,
    }
}

/// 組み込み項目の推奨位置。利用者配置が空のときはこの位置を使う。
pub const CHROME_ITEMS: &[BuiltinChromeItem] = &[
    command(
        "chrome.header-menu",
        crate::ids::COMMAND_OPEN_HEADER_MENU,
        ChromeRegion::Start,
        10,
        ChromeItemVisibility::Always,
    ),
    command(
        "chrome.toggle-left-zone",
        crate::ids::COMMAND_TOGGLE_LEFT_ZONE,
        ChromeRegion::Start,
        20,
        ChromeItemVisibility::PanelControls,
    ),
    command(
        "chrome.toggle-bottom-zone",
        crate::ids::COMMAND_TOGGLE_BOTTOM_ZONE,
        ChromeRegion::Start,
        21,
        ChromeItemVisibility::PanelControls,
    ),
    command(
        "chrome.toggle-right-zone",
        crate::ids::COMMAND_TOGGLE_RIGHT_ZONE,
        ChromeRegion::Start,
        22,
        ChromeItemVisibility::PanelControls,
    ),
    command(
        "chrome.open-search",
        crate::ids::COMMAND_OPEN_QUICK_SEARCH,
        ChromeRegion::End,
        40,
        ChromeItemVisibility::Always,
    ),
    command(
        "chrome.open-notifications",
        crate::ids::COMMAND_OPEN_NOTIFICATIONS,
        ChromeRegion::End,
        41,
        ChromeItemVisibility::Always,
    ),
    command(
        "chrome.open-settings-menu",
        crate::ids::COMMAND_OPEN_SETTINGS_MENU,
        ChromeRegion::End,
        42,
        ChromeItemVisibility::Always,
    ),
    widget(
        "chrome.breadcrumb",
        ChromeWidget::Breadcrumb,
        ChromeRegion::Start,
        10,
    ),
    widget(
        "chrome.status",
        ChromeWidget::Status,
        ChromeRegion::Center,
        10,
    ),
    widget(
        "chrome.cursor-position",
        ChromeWidget::CursorPosition,
        ChromeRegion::End,
        10,
    ),
    widget(
        "chrome.line-ending",
        ChromeWidget::LineEnding,
        ChromeRegion::End,
        20,
    ),
    widget(
        "chrome.encoding",
        ChromeWidget::Encoding,
        ChromeRegion::End,
        30,
    ),
];
