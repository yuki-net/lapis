//! パネル内 UI ツリーの宣言語彙。
//!
//! 機能・拡張はノードの木と状態のキーだけを宣言し、値の解決と描画は
//! Client 共通の描画器が行う。この crate は GPUI に依存せず、serde で
//! 外部拡張の JSON から読める形だけを定義する。
//!
//! 静的な UI を宣言し、動的な値は [`UiBinding`] で機能側の [`UiState`] を
//! 参照する。イベントはノード ID とアクション名、必要ならリスト項目の
//! キーを返す。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::extension_ui::ScrollAxis;

mod dialog;
mod menu;
mod validate;

#[cfg(test)]
mod tests;

pub use dialog::{
    DIALOG_ACTION_CANCEL, DIALOG_ACTION_CONFIRM, DialogField, DialogOutcome, DialogRequest,
    DialogResult, DialogTone, DialogValues,
};
pub use menu::{MenuCondition, MenuContext, PanelMenu};

pub const PANEL_UI_CONTRACT: &str = "snowfairy.extension.panel";
pub const PANEL_UI_VERSION: &str = "1.0.0";
pub const PANEL_UI_SCHEMA: u32 = 1;
/// 1 パネルで描画できるノード数。大量リストは専用ビューに残す。
pub const MAX_PANEL_UI_NODES: usize = 1024;
/// 1 つの list / tree が描画時に展開する最大行数。超過分は切り捨てる。
pub const MAX_PANEL_UI_ROWS: usize = 256;
/// ツリーの最大深さ。テンプレート内の入れ子も含む。
pub const MAX_PANEL_UI_DEPTH: usize = 32;

macro_rules! declared_id {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self::new(value)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self::new(value)
            }
        }
    };
}

declared_id!(PanelUiId);
declared_id!(UiNodeId);
declared_id!(UiAction);
declared_id!(UiItemKey);

/// パネル 1 面分の宣言。schema は `PANEL_UI_SCHEMA` と一致する必要がある。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelUi {
    pub schema: u32,
    pub root: UiNode,
}

impl PanelUi {
    pub fn new(root: UiNode) -> Self {
        Self {
            schema: PANEL_UI_SCHEMA,
            root,
        }
    }

    /// 提供元 ID に束縛して検証する。外部拡張のノード ID とアクション名は
    /// 提供元の名前空間に限定する。組み込み（`snowfairy.core`）だけは制約を外す。
    pub fn validate(&self, owner: &str) -> Result<(), String> {
        validate::validate(self, owner)
    }
}

/// ツリーの 1 ノード。ID はツリー全体で一意にする。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiNode {
    pub id: UiNodeId,
    /// 偽なら描画しない。リスト項目内では項目の値も参照できる。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<UiBinding>,
    #[serde(flatten)]
    pub kind: UiNodeKind,
}

impl UiNode {
    pub fn new(id: impl Into<UiNodeId>, kind: UiNodeKind) -> Self {
        Self {
            id: id.into(),
            visible: None,
            kind,
        }
    }

    pub fn visible(mut self, visible: UiBinding) -> Self {
        self.visible = Some(visible);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiNodeKind {
    Column(UiBox),
    Row(UiBox),
    /// 縦または横に等分する分割。子は 2 個以上。
    Split(UiSplit),
    Text(UiText),
    Button(UiButton),
    Input(UiInput),
    List(UiList),
    Tree(UiTree),
    Form(UiForm),
    Scroll(UiScroll),
    Separator(UiSeparator),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiBox {
    #[serde(default)]
    pub gap: f32,
    /// 全辺の内側余白。
    #[serde(default)]
    pub padding: f32,
    #[serde(default)]
    pub padding_x: f32,
    #[serde(default)]
    pub padding_top: f32,
    #[serde(default)]
    pub padding_bottom: f32,
    #[serde(default)]
    pub margin_top: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<UiFill>,
    #[serde(default)]
    pub justify: UiJustify,
    #[serde(default)]
    pub children: Vec<UiNode>,
}

impl Default for UiBox {
    fn default() -> Self {
        Self {
            gap: 0.0,
            padding: 0.0,
            padding_x: 0.0,
            padding_top: 0.0,
            padding_bottom: 0.0,
            margin_top: 0.0,
            fill: None,
            justify: UiJustify::Start,
            children: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiFill {
    #[default]
    None,
    Card,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiJustify {
    #[default]
    Start,
    Between,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAxis {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiSplit {
    #[serde(default)]
    pub direction: UiAxis,
    pub children: Vec<UiNode>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiTone {
    #[default]
    Primary,
    Secondary,
    Danger,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiWeight {
    #[default]
    Normal,
    Semibold,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiText {
    pub value: UiBinding,
    #[serde(default)]
    pub tone: UiTone,
    #[serde(default)]
    pub weight: UiWeight,
    /// 省略時は 12px。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    #[serde(default)]
    pub margin_top: f32,
}

impl Default for UiText {
    fn default() -> Self {
        Self {
            value: UiBinding::text(""),
            tone: UiTone::Primary,
            weight: UiWeight::Normal,
            size: None,
            margin_top: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiButton {
    pub label: UiBinding,
    pub action: UiAction,
    #[serde(default)]
    pub primary: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiInput {
    pub value: UiBinding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<UiBinding>,
    /// 入力欄を開く・確定するなど、利用者操作で返すアクション。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<UiAction>,
}

/// 状態の行リストを、`item` をテンプレートとして繰り返し描画する。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiList {
    pub items: UiBinding,
    pub item: Box<UiNode>,
    #[serde(default)]
    pub gap: f32,
}

/// 行リストを深さ付きで描画する。各項目の `depth`（数値）だけ字下げする。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiTree {
    pub items: UiBinding,
    pub item: Box<UiNode>,
    #[serde(default)]
    pub gap: f32,
    /// 深さ 1 あたりの字下げ。省略時は 12px。
    #[serde(default = "default_tree_indent")]
    pub indent: f32,
}

fn default_tree_indent() -> f32 {
    12.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiForm {
    #[serde(default)]
    pub gap: f32,
    #[serde(default)]
    pub children: Vec<UiNode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiScroll {
    #[serde(default)]
    pub axis: ScrollAxis,
    pub child: Box<UiNode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiSeparator {
    #[serde(default)]
    pub spacing: f32,
}

/// 値の参照元。`State` はパネル全体の状態、`Item` は描画中のリスト項目。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum UiBinding {
    Literal { value: UiValue },
    State { key: String },
    Item { key: String },
}

impl UiBinding {
    pub fn literal(value: UiValue) -> Self {
        Self::Literal { value }
    }

    pub fn text(value: impl Into<String>) -> Self {
        Self::Literal {
            value: UiValue::Text(value.into()),
        }
    }

    pub fn boolean(value: bool) -> Self {
        Self::Literal {
            value: UiValue::Bool(value),
        }
    }

    pub fn state(key: impl Into<String>) -> Self {
        Self::State { key: key.into() }
    }

    pub fn item(key: impl Into<String>) -> Self {
        Self::Item { key: key.into() }
    }
}

/// バインディングが返す値。大量行の仮想化は持たず、行リストは件数を
/// 絞って供給する前提にする。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum UiValue {
    Text(String),
    Bool(bool),
    Number(f64),
    Items(Vec<UiItem>),
}

impl UiValue {
    /// 表示用の文字列。型が違う場合は `None`（呼び出し側がフォールバックを決める）。
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn boolean(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn items(&self) -> Option<&[UiItem]> {
        match self {
            Self::Items(items) => Some(items),
            _ => None,
        }
    }
}

/// リスト 1 行分の値。`key` はアクションのペイロードに使う安定 ID。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiItem {
    pub key: UiItemKey,
    #[serde(default)]
    pub values: BTreeMap<String, UiValue>,
}

impl UiItem {
    pub fn new(key: impl Into<UiItemKey>) -> Self {
        Self {
            key: key.into(),
            values: BTreeMap::new(),
        }
    }

    pub fn with(mut self, key: impl Into<String>, value: UiValue) -> Self {
        self.values.insert(key.into(), value);
        self
    }

    pub fn get(&self, key: &str) -> Option<&UiValue> {
        self.values.get(key)
    }
}

/// 機能側が供給する読み取り専用の状態。キーは宣言の `State` バインディング
/// と一致させる。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiState {
    #[serde(default)]
    pub values: BTreeMap<String, UiValue>,
}

impl UiState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: impl Into<String>, value: UiValue) {
        self.values.insert(key.into(), value);
    }

    pub fn text(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.insert(key, UiValue::Text(value.into()));
    }

    pub fn boolean(&mut self, key: impl Into<String>, value: bool) {
        self.insert(key, UiValue::Bool(value));
    }

    pub fn items(&mut self, key: impl Into<String>, value: Vec<UiItem>) {
        self.insert(key, UiValue::Items(value));
    }

    pub fn get(&self, key: &str) -> Option<&UiValue> {
        self.values.get(key)
    }
}

/// 描画器が機能側へ返す操作イベント。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiActionEvent {
    pub node: UiNodeId,
    pub action: UiAction,
    /// リスト項目内の操作なら、その項目のキー。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<UiItemKey>,
    /// 入力欄など、操作時の値を伴う場合の文字列。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}
