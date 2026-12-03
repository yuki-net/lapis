//! パネル外 UI（バー・ボタン・メニュー・コマンド）の宣言語彙。
//!
//! 宣言は提供元（コア機能・拡張）が持ち、表示位置や表示状態は利用者データ
//! [`ChromeLayout`] が持つ。両者を分けることで、後から配置編集を足しても
//! 宣言スキーマを作り直さずに済む。

use serde::{Deserialize, Serialize};

use crate::extension_ui::{CommandId, IconId};
use crate::localization::MessageId;

/// パネル外の面。上下左右はそれぞれ独立したバーとして扱う。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeSurface {
    TopBar,
    BottomBar,
    LeftBar,
    RightBar,
}

impl ChromeSurface {
    pub const ALL: [Self; 4] = [Self::TopBar, Self::BottomBar, Self::LeftBar, Self::RightBar];

    pub const fn id(self) -> &'static str {
        match self {
            Self::TopBar => "top-bar",
            Self::BottomBar => "bottom-bar",
            Self::LeftBar => "left-bar",
            Self::RightBar => "right-bar",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::TopBar => "chrome.surface.top",
            Self::BottomBar => "chrome.surface.bottom",
            Self::LeftBar => "chrome.surface.left",
            Self::RightBar => "chrome.surface.right",
        }
    }
}

/// バー内の配置領域。左右の並びは End が右端になる。
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeRegion {
    #[default]
    Start,
    Center,
    End,
}

impl ChromeRegion {
    pub const ALL: [Self; 3] = [Self::Start, Self::Center, Self::End];
}

/// バー項目を出す条件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeItemVisibility {
    #[default]
    Always,
    /// ヘッダーのパネル開閉ボタン群と同じ表示設定に従う。
    PanelControls,
}

/// コマンドではない下部バー等のウィジェット。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeWidget {
    Breadcrumb,
    Status,
    CursorPosition,
    LineEnding,
    Encoding,
}

impl ChromeWidget {
    pub const ALL: [Self; 5] = [
        Self::Breadcrumb,
        Self::Status,
        Self::CursorPosition,
        Self::LineEnding,
        Self::Encoding,
    ];

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Breadcrumb => "chrome.widget.breadcrumb",
            Self::Status => "chrome.widget.status",
            Self::CursorPosition => "chrome.widget.cursor-position",
            Self::LineEnding => "chrome.widget.line-ending",
            Self::Encoding => "chrome.widget.encoding",
        }
    }
}

/// バー項目の供給元。コマンド・組み込みウィジェット・利用者作成ショートカット。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeSlotSource {
    Command(CommandId),
    Widget(ChromeWidget),
    /// 利用者が作成したカスタムショートカット。ID は [`CustomShortcut`] を参照する。
    Custom(String),
}

impl ChromeSlotSource {
    pub fn kind(&self) -> ChromeSlotSourceKind {
        match self {
            Self::Command(_) => ChromeSlotSourceKind::Command,
            Self::Widget(_) => ChromeSlotSourceKind::Widget,
            Self::Custom(_) => ChromeSlotSourceKind::Custom,
        }
    }

    pub fn command(&self) -> Option<&CommandId> {
        match self {
            Self::Command(command) => Some(command),
            Self::Widget(_) | Self::Custom(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeSlotSourceKind {
    Command,
    Widget,
    Custom,
}

/// タブの表示形式。`Default` はメイン・下バーをアイコン＋テキスト、
/// 左右サイドバーをアイコンのみにする。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabDisplay {
    #[default]
    Default,
    Text,
    Icon,
    Both,
}

impl TabDisplay {
    pub const ALL: [Self; 4] = [Self::Default, Self::Text, Self::Icon, Self::Both];

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Default => "chrome.tab-display.default",
            Self::Text => "chrome.tab-display.text",
            Self::Icon => "chrome.tab-display.icon",
            Self::Both => "chrome.tab-display.both",
        }
    }

    pub const fn shows_icon(self) -> bool {
        matches!(self, Self::Default | Self::Icon | Self::Both)
    }

    /// `Default` は Fleet 型に合わせ、左右サイドバーだけアイコンのみにする。
    pub const fn shows_label(self, sidebar: bool) -> bool {
        match self {
            Self::Default => !sidebar,
            Self::Text | Self::Both => true,
            Self::Icon => false,
        }
    }
}

/// 左右サイドバーのタブ列数。2 列は固定幅のアイコングリッドにする。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SidebarColumns {
    #[default]
    One,
    Two,
}

impl SidebarColumns {
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::One => "chrome.sidebar.one-column",
            Self::Two => "chrome.sidebar.two-columns",
        }
    }
}

/// 1 コマンドの宣言。アイコンとラベルは必須で、空にできない。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDeclaration {
    pub id: CommandId,
    pub label: MessageId,
    pub icon: IconId,
    #[serde(default)]
    pub category: Option<MessageId>,
    #[serde(default)]
    pub order: i32,
    /// 既定 Keymap のショートカット。表示は Keymap の解決結果を使う。
    #[serde(default)]
    pub shortcuts: Vec<String>,
    /// Command Palette に表示するか。Menu 専用コマンドを混ぜない。
    #[serde(default)]
    pub palette: bool,
    /// GPUI の専用 Action を持たず `InvokeCommand` で実行するか。
    #[serde(default)]
    pub invoke: bool,
}

impl CommandDeclaration {
    pub fn new(
        id: impl Into<CommandId>,
        label: impl Into<MessageId>,
        icon: impl Into<IconId>,
        order: i32,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: icon.into(),
            category: None,
            order,
            shortcuts: Vec::new(),
            palette: false,
            invoke: false,
        }
    }

    pub fn shortcut(mut self, keystroke: impl Into<String>) -> Self {
        let keystroke = keystroke.into();
        if !keystroke.is_empty() && !self.shortcuts.contains(&keystroke) {
            self.shortcuts.push(keystroke);
        }
        self
    }

    pub fn palette(mut self) -> Self {
        self.palette = true;
        self
    }

    pub fn invoke(mut self) -> Self {
        self.invoke = true;
        self
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.as_str().is_empty()
            || self.label.as_str().is_empty()
            || self.icon.as_str().is_empty()
        {
            return Err("コマンド宣言の ID・ラベル・アイコンは必須です".into());
        }
        Ok(())
    }
}

/// バーに置く項目。コマンドのアイコンとラベルは参照先から解決する。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChromeItemDeclaration {
    pub id: String,
    pub source: ChromeSlotSource,
    pub surface: ChromeSurface,
    pub region: ChromeRegion,
    pub order: i32,
    pub visibility: ChromeItemVisibility,
}

impl<'de> Deserialize<'de> for ChromeItemDeclaration {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Wire {
            id: String,
            #[serde(default)]
            source: Option<ChromeSlotSource>,
            /// Stage 1A の `command` だけを持つ旧形式。
            #[serde(default)]
            command: Option<CommandId>,
            surface: ChromeSurface,
            region: ChromeRegion,
            order: i32,
            #[serde(default)]
            visibility: ChromeItemVisibility,
        }

        let wire = Wire::deserialize(deserializer)?;
        let source = wire
            .source
            .or_else(|| wire.command.map(ChromeSlotSource::Command))
            .ok_or_else(|| {
                <D::Error as serde::de::Error>::custom(
                    "ChromeItemDeclaration には source か command が必要です",
                )
            })?;
        Ok(Self {
            id: wire.id,
            source,
            surface: wire.surface,
            region: wire.region,
            order: wire.order,
            visibility: wire.visibility,
        })
    }
}

/// 利用者が作成したショートカット。表示位置は [`ChromeSlotPlacement`] が持つ。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomShortcut {
    pub id: String,
    /// 参照先コマンドの翻訳キー。作成時の表示言語へ固定しない。
    pub label: MessageId,
    /// 拡張 View のようにコア Localizer では解決できない表示名。
    /// 作成時に解決した文字列を保持し、無ければ `label` をコアで解決する。
    #[serde(default)]
    pub resolved_label: Option<String>,
    pub command: CommandId,
    pub icon: IconId,
}

impl CustomShortcut {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() || self.label.as_str().is_empty() || self.command.as_str().is_empty()
        {
            return Err("カスタムショートカットの ID・ラベル・コマンドは必須です".into());
        }
        if self.icon.as_str().is_empty() {
            return Err("カスタムショートカットのアイコンは必須です".into());
        }
        Ok(())
    }
}

/// 1 項目の利用者配置。宣言に無い ID は描画時に無視する。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChromeSlotPlacement {
    pub id: String,
    pub surface: ChromeSurface,
    pub region: ChromeRegion,
    pub order: i32,
    #[serde(default)]
    pub hidden: bool,
}

/// ドロップダウンメニューの宣言。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuDeclaration {
    pub id: String,
    pub label: MessageId,
    pub icon: IconId,
    pub order: i32,
}

/// メニュー項目。コマンド参照が無い項目は無効項目として表示する。
///
/// パネル外のドロップダウンと、パネル内の右クリックメニュー
/// （[`super::PanelMenu`]）が同じ型を使う。`visibility` / `enabled` は
/// [`super::MenuContext`] の現在値で評価する。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItemDeclaration {
    pub id: String,
    pub menu: String,
    pub label: MessageId,
    #[serde(default)]
    pub command: Option<CommandId>,
    pub order: i32,
    #[serde(default)]
    pub separator_before: bool,
    /// Keymap に Binding が無い場合の表示専用ショートカット。
    #[serde(default)]
    pub shortcut_hint: Option<String>,
    /// 項目のアイコン。パネル内メニューの動的項目などで使う。
    #[serde(default)]
    pub icon: Option<IconId>,
    /// 行の字下げ段数。動的な階層項目の表示に使う。
    #[serde(default)]
    pub indent: u32,
    /// 選択中として強調するか。
    #[serde(default)]
    pub selected: bool,
    #[serde(default)]
    pub visibility: super::MenuCondition,
    #[serde(default)]
    pub enabled: super::MenuCondition,
}

/// 利用者が所有する配置データ。宣言とは別に保存する。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChromeLayout {
    pub top_bar: bool,
    pub bottom_bar: bool,
    /// フッターだけ高さを可変にする。上・左・右は固定。
    pub bottom_bar_height: f32,
    /// 全バーのタブ表示形式。`Default` は Fleet 型の面ごとの既定を使う。
    pub tab_display: TabDisplay,
    /// 左右サイドバーのタブ列数。
    pub sidebar_columns: SidebarColumns,
    /// 配置の実体。空の間は宣言の推奨位置をそのまま使う。
    /// 一度でも編集すると全項目を実体化し、並び順をここで所有する。
    pub slots: Vec<ChromeSlotPlacement>,
    /// 利用者が作成したショートカット。
    pub custom_shortcuts: Vec<CustomShortcut>,
    /// Stage 1A の上バー順。読み込み時だけ使い、保存は `slots` へ一本化する。
    #[serde(default, rename = "top_items", skip_serializing)]
    pub legacy_top_items: Vec<CommandId>,
}

impl Default for ChromeLayout {
    fn default() -> Self {
        Self {
            top_bar: true,
            bottom_bar: true,
            bottom_bar_height: 31.0,
            // 既存のファイルアイコンを維持し、ツールタブにもアイコンを出す。
            tab_display: TabDisplay::Default,
            sidebar_columns: SidebarColumns::One,
            slots: Vec::new(),
            custom_shortcuts: Vec::new(),
            legacy_top_items: Vec::new(),
        }
    }
}

impl ChromeLayout {
    pub const MIN_BOTTOM_BAR_HEIGHT: f32 = 20.0;
    pub const MAX_BOTTOM_BAR_HEIGHT: f32 = 120.0;

    /// 保存値の範囲外・重複を読み込み時に正規化する。
    pub fn normalized(mut self) -> Self {
        let height = if self.bottom_bar_height.is_finite() {
            self.bottom_bar_height
        } else {
            Self::default().bottom_bar_height
        };
        self.bottom_bar_height =
            height.clamp(Self::MIN_BOTTOM_BAR_HEIGHT, Self::MAX_BOTTOM_BAR_HEIGHT);
        let mut seen = std::collections::HashSet::new();
        self.slots.retain(|slot| !slot.id.is_empty());
        self.slots.retain(|slot| seen.insert(slot.id.clone()));
        self.custom_shortcuts.retain(|shortcut| {
            !shortcut.id.is_empty()
                && !shortcut.label.as_str().is_empty()
                && !shortcut.command.as_str().is_empty()
                && !shortcut.icon.as_str().is_empty()
        });
        let mut custom_ids = std::collections::HashSet::new();
        self.custom_shortcuts
            .retain(|shortcut| custom_ids.insert(shortcut.id.clone()));
        let mut legacy_ids = std::collections::HashSet::new();
        self.legacy_top_items
            .retain(|command| legacy_ids.insert(command.clone()));
        self
    }

    pub fn toggle_top_bar(&mut self) -> bool {
        self.top_bar = !self.top_bar;
        self.top_bar
    }

    pub fn toggle_bottom_bar(&mut self) -> bool {
        self.bottom_bar = !self.bottom_bar;
        self.bottom_bar
    }

    pub fn custom_shortcut(&self, id: &str) -> Option<&CustomShortcut> {
        self.custom_shortcuts
            .iter()
            .find(|shortcut| shortcut.id == id)
    }
}

#[cfg(test)]
mod tests;
