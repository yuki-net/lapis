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
