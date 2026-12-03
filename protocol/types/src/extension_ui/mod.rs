//! 拡張が公開する UI 宣言の語彙。
//!
//! 配置・表示名・アイコン・表示条件などの宣言情報だけを型として持つ。GPUI の
//! View・Entity の生成、宣言の解決、Feature の状態管理は Client 側の内部
//! レジストリが所有し、この crate へ持ち込まない。

mod activation;
mod chrome;
mod contribution;
mod feature;
mod ids;
mod panel;
mod persistence;
mod static_chrome;
mod static_contributions;
mod static_views;

pub use crate::localization::MessageId;
pub use activation::ActivationCondition;
pub use chrome::{
    ChromeItemDeclaration, ChromeItemVisibility, ChromeLayout, ChromeRegion, ChromeSlotPlacement,
    ChromeSlotSource, ChromeSlotSourceKind, ChromeSurface, ChromeWidget, CommandDeclaration,
    CustomShortcut, MenuDeclaration, MenuItemDeclaration, SidebarColumns, TabDisplay,
};
pub use contribution::{
    PanelScrollPolicy, ScrollAxis, TabReference, ToolInstancePolicy, UiContribution, UiSlot,
    ViewPlacementCapabilities, ViewVisibility, ZonePosition,
};
pub use feature::{FeatureDescriptor, FeatureKind};
pub use ids::{
    CommandId, FeatureId, IconId, IconThemeId, KeymapId, ThemeId, ViewId, ViewInstanceId,
    WorkspaceCapabilityId,
};
pub use panel::{
    DIALOG_ACTION_CANCEL, DIALOG_ACTION_CONFIRM, DialogField, DialogOutcome, DialogRequest,
    DialogResult, DialogTone, DialogValues, MAX_PANEL_UI_DEPTH, MAX_PANEL_UI_NODES,
    MAX_PANEL_UI_ROWS, MenuCondition, MenuContext, PANEL_UI_CONTRACT, PANEL_UI_SCHEMA,
    PANEL_UI_VERSION, PanelMenu, PanelUi, PanelUiId, UiAction, UiActionEvent, UiAxis, UiBinding,
    UiBox, UiButton, UiFill, UiForm, UiInput, UiItem, UiItemKey, UiJustify, UiList, UiNode,
    UiNodeId, UiNodeKind, UiScroll, UiSeparator, UiSplit, UiState, UiText, UiTone, UiTree, UiValue,
    UiWeight,
};
pub use persistence::PersistedResource;
pub use static_chrome::{
    CORE_MENUS, CORE_OWNER, STATIC_CHROME_CONTRACT, STATIC_CHROME_VERSION, StaticChrome,
};
pub use static_contributions::{
    ContributedSetting, ContributedTheme, ContributedTranslation, STATIC_CONTRIBUTIONS_CONTRACT,
    STATIC_CONTRIBUTIONS_VERSION, StaticContributions,
};
pub use static_views::{
    ContributedView, ContributedZone, STATIC_VIEWS_CONTRACT, STATIC_VIEWS_VERSION, StaticViews,
};
