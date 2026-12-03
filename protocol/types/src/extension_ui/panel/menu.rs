//! パネル内の右クリックメニュー宣言。
//!
//! メニュー項目はパネル外と同じ [`MenuItemDeclaration`] を使う。表示条件と
//! 有効条件は [`MenuCondition`] で宣言し、機能側は描画前に [`MenuContext`]
//! へ現在値を入れる。描画器は条件の評価結果だけを見る。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::extension_ui::CORE_OWNER;

use super::super::chrome::MenuItemDeclaration;

/// 条件の評価に使う真偽値の集合。未設定のキーは偽として扱う。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuContext {
    #[serde(default)]
    pub values: BTreeMap<String, bool>,
}

impl MenuContext {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: impl Into<String>, value: bool) {
        self.values.insert(key.into(), value);
    }

    pub fn get(&self, key: &str) -> bool {
        self.values.get(key).copied().unwrap_or(false)
    }
}

/// メニュー項目を出す・有効にする条件。
///
/// `all` は全キーが真、`any` は 1 つ以上が真、`none` は全キーが偽であること
/// を要求する。空の条件は常に成立する。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuCondition {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub any: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub none: Vec<String>,
}

impl MenuCondition {
    pub fn always() -> Self {
        Self::default()
    }

    pub fn when(key: impl Into<String>) -> Self {
        Self {
            all: vec![key.into()],
            ..Self::default()
        }
    }

    pub fn unless(key: impl Into<String>) -> Self {
        Self {
            none: vec![key.into()],
            ..Self::default()
        }
    }

    pub fn matches(&self, context: &MenuContext) -> bool {
        self.all.iter().all(|key| context.get(key))
            && (self.any.is_empty() || self.any.iter().any(|key| context.get(key)))
            && self.none.iter().all(|key| !context.get(key))
    }
}

/// パネル 1 面分の右クリックメニュー宣言。
///
/// `items` の `menu` はこの `id` と一致させる。動的な項目（接続先一覧など）は
/// 機能側が同じ `MenuItemDeclaration` を組み立てて末尾へ足す。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelMenu {
    pub id: String,
    pub items: Vec<MenuItemDeclaration>,
}

impl PanelMenu {
    pub fn new(id: impl Into<String>, items: Vec<MenuItemDeclaration>) -> Self {
        Self {
            id: id.into(),
            items,
        }
    }

    /// 表示条件を満たす項目を `order` 順で返す。
    pub fn visible_items(&self, context: &MenuContext) -> Vec<&MenuItemDeclaration> {
        let mut items = self
            .items
            .iter()
            .filter(|item| item.visibility.matches(context))
            .collect::<Vec<_>>();
        items.sort_by_key(|item| (item.order, item.id.as_str()));
        items
    }

    /// 項目 ID・メニュー ID・コマンド名の形を検証する。
    pub fn validate(&self, owner: &str) -> Result<(), String> {
        if !valid_identifier(&self.id) || !owned(&self.id, owner) {
            return Err(format!(
                "パネルメニュー ID が不正または提供元の名前空間外です: {}",
                self.id
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        for item in &self.items {
            if item.menu != self.id {
                return Err(format!(
                    "メニュー項目の menu が宣言と一致しません: {}",
                    item.id
                ));
            }
            if !valid_identifier(&item.id) || !owned(&item.id, owner) {
                return Err(format!(
                    "メニュー項目 ID が不正または提供元の名前空間外です: {}",
                    item.id
                ));
            }
            if !ids.insert(item.id.as_str()) {
                return Err(format!("メニュー項目 ID が重複しています: {}", item.id));
            }
            if let Some(command) = &item.command
                && (!valid_identifier(command.as_str()) || !owned(command.as_str(), owner))
            {
                return Err(format!(
                    "メニュー項目のコマンドが不正または提供元の名前空間外です: {}",
                    command.as_str()
                ));
            }
        }
        Ok(())
    }
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
}

fn owned(id: &str, owner: &str) -> bool {
    owner == CORE_OWNER || (id.starts_with(owner) && id.as_bytes().get(owner.len()) == Some(&b'.'))
}
