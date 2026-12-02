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
    pub const fn id(self) -> &'static str {
        match self {
            Self::TopBar => "top-bar",
            Self::BottomBar => "bottom-bar",
            Self::LeftBar => "left-bar",
            Self::RightBar => "right-bar",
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

/// バー項目を出す条件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChromeItemVisibility {
    #[default]
    Always,
    /// ヘッダーのパネル開閉ボタン群と同じ表示設定に従う。
    PanelControls,
}

/// タブの表示形式。アイコン所持を必須にした上で切り替える。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TabDisplay {
    #[default]
    Text,
    Icon,
    Both,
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

/// バーに置く項目。アイコンとラベルは参照先コマンドから解決する。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChromeItemDeclaration {
    pub id: String,
    pub command: CommandId,
    pub surface: ChromeSurface,
    pub region: ChromeRegion,
    pub order: i32,
    #[serde(default)]
    pub visibility: ChromeItemVisibility,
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
}

/// 利用者が所有する配置データ。宣言とは別に保存する。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChromeLayout {
    pub top_bar: bool,
    pub bottom_bar: bool,
    /// フッターだけ高さを可変にする。上・左・右は固定。
    pub bottom_bar_height: f32,
    /// 上バーの項目順。宣言に無い項目は無視し、載っていない項目は宣言順で後ろに置く。
    pub top_items: Vec<CommandId>,
    pub tab_display: TabDisplay,
}

impl Default for ChromeLayout {
    fn default() -> Self {
        Self {
            top_bar: true,
            bottom_bar: true,
            bottom_bar_height: 31.0,
            top_items: Vec::new(),
            // 既存のファイルアイコンを維持し、ツールタブにもアイコンを出す。
            tab_display: TabDisplay::Both,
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
        self.top_items.retain(|item| seen.insert(item.clone()));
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_requires_id_label_and_icon() {
        assert!(
            CommandDeclaration::new("lapis.command.save", "command.save", "save", 0)
                .validate()
                .is_ok()
        );
        assert!(
            CommandDeclaration::new("", "command.save", "save", 0)
                .validate()
                .is_err()
        );
        assert!(
            CommandDeclaration::new("lapis.command.save", "command.save", "", 0)
                .validate()
                .is_err()
        );
    }

    #[test]
    fn layout_defaults_keep_icons_and_clamps_bottom_height() {
        let layout: ChromeLayout = serde_json::from_str("{}").unwrap();
        assert!(layout.top_bar);
        assert!(layout.bottom_bar);
        assert_eq!(layout.tab_display, TabDisplay::Both);
        let mut layout = ChromeLayout {
            bottom_bar_height: 10_000.0,
            top_items: vec![
                CommandId::new("a"),
                CommandId::new("a"),
                CommandId::new("b"),
            ],
            ..Default::default()
        }
        .normalized();
        assert_eq!(
            layout.bottom_bar_height,
            ChromeLayout::MAX_BOTTOM_BAR_HEIGHT
        );
        assert_eq!(layout.top_items, ["a".into(), "b".into()]);
        assert!(!layout.toggle_top_bar());
        assert!(!layout.toggle_bottom_bar());
    }

    #[test]
    fn layout_round_trips_through_json() {
        let layout = ChromeLayout {
            top_bar: false,
            bottom_bar_height: 48.0,
            top_items: vec!["lapis.command.open-search".into()],
            tab_display: TabDisplay::Both,
            ..Default::default()
        };
        let encoded = serde_json::to_string(&layout).unwrap();
        assert_eq!(
            serde_json::from_str::<ChromeLayout>(&encoded).unwrap(),
            layout
        );
    }
}
