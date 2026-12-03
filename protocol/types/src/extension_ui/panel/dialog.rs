//! 確認・入力ダイアログの宣言と非同期の結果契約。
//!
//! 呼び出し元は [`DialogRequest`] を渡してダイアログを開き、同じ `id` を持つ
//! [`DialogResult`] を後から受け取る。結果は要求 ID で照合し、古い結果は
//! 呼び出し側が捨てる。表示ツリーは PanelUi の text / input / button / row /
//! column だけで組み立てる。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::extension_ui::CORE_OWNER;

use super::{
    PanelUi, UiAction, UiBinding, UiBox, UiButton, UiInput, UiJustify, UiNode, UiNodeKind, UiText,
    UiTone, UiValue, UiWeight,
};

pub const DIALOG_ACTION_CONFIRM: &str = "snowfairy.core.dialog.confirm";
pub const DIALOG_ACTION_CANCEL: &str = "snowfairy.core.dialog.cancel";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogTone {
    #[default]
    Info,
    Warning,
    Danger,
}

/// 入力欄 1 つ分の宣言。`key` は結果の値のキーになる。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogField {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub placeholder: Option<String>,
}

impl DialogField {
    pub fn new(key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            value: String::new(),
            placeholder: None,
        }
    }

    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }
}

/// ダイアログを開く要求。`id` は結果の照合に使う。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogRequest {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub message: Option<String>,
    pub confirm_label: String,
    #[serde(default)]
    pub cancel_label: Option<String>,
    #[serde(default)]
    pub fields: Vec<DialogField>,
    #[serde(default)]
    pub tone: DialogTone,
}

impl DialogRequest {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        confirm_label: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            message: None,
            confirm_label: confirm_label.into(),
            cancel_label: None,
            fields: Vec::new(),
            tone: DialogTone::Info,
        }
    }

    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }

    pub fn cancel(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }

    pub fn field(mut self, field: DialogField) -> Self {
        self.fields.push(field);
        self
    }

    pub fn tone(mut self, tone: DialogTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn validate(&self) -> Result<(), String> {
        if !valid_identifier(&self.id) {
            return Err("ダイアログ ID が不正です".into());
        }
        if self.title.trim().is_empty() || self.confirm_label.trim().is_empty() {
            return Err("ダイアログのタイトルと確認ラベルは必須です".into());
        }
        let mut keys = std::collections::BTreeSet::new();
        for field in &self.fields {
            if !valid_identifier(&field.key) || field.label.trim().is_empty() {
                return Err("ダイアログの入力欄のキーまたはラベルが不正です".into());
            }
            if !keys.insert(field.key.as_str()) {
                return Err(format!(
                    "ダイアログの入力欄キーが重複しています: {}",
                    field.key
                ));
            }
        }
        // 接頭辞と行・ラベルの接尾辞を含めた最終ノード ID の長さと一意性を、
        // 実際に組み立てたツリーで検査する。
        self.panel_ui().validate(CORE_OWNER)
    }

    /// ルートノードの ID。要求ごとに一意にする。
    pub fn node_id(&self) -> String {
        format!("snowfairy.core.dialog.{}", self.id)
    }

    pub fn field_node_id(&self, key: &str) -> String {
        format!("{}.field.{key}", self.node_id())
    }

    pub fn confirm_node_id(&self) -> String {
        format!("{}.confirm", self.node_id())
    }

    pub fn cancel_node_id(&self) -> String {
        format!("{}.cancel", self.node_id())
    }

    /// ダイアログ本体を PanelUi の基本ノードだけで組み立てる。
    pub fn panel_ui(&self) -> PanelUi {
        let base = self.node_id();
        let mut children = vec![UiNode::new(
            format!("{base}.title"),
            UiNodeKind::Text(UiText {
                value: UiBinding::text(self.title.clone()),
                tone: match self.tone {
                    DialogTone::Info => UiTone::Primary,
                    DialogTone::Warning | DialogTone::Danger => UiTone::Danger,
                },
                weight: UiWeight::Semibold,
                size: Some(14.0),
                margin_top: 0.0,
            }),
        )];
        if let Some(message) = self.message.as_ref().filter(|text| !text.trim().is_empty()) {
            children.push(UiNode::new(
                format!("{base}.message"),
                UiNodeKind::Text(UiText {
                    value: UiBinding::text(message.clone()),
                    tone: UiTone::Secondary,
                    weight: UiWeight::Normal,
                    size: Some(12.0),
                    margin_top: 0.0,
                }),
            ));
        }
        for field in &self.fields {
            let input = UiNode::new(
                self.field_node_id(&field.key),
                UiNodeKind::Input(UiInput {
                    value: UiBinding::literal(UiValue::Text(field.value.clone())),
                    placeholder: field
                        .placeholder
                        .clone()
                        .map(|text| UiBinding::literal(UiValue::Text(text))),
                    action: None,
                }),
            );
            let label = UiNode::new(
                format!("{base}.label.{}", field.key),
                UiNodeKind::Text(UiText {
                    value: UiBinding::text(field.label.clone()),
                    tone: UiTone::Secondary,
                    weight: UiWeight::Normal,
                    size: Some(11.0),
                    margin_top: 0.0,
                }),
            );
            children.push(UiNode::new(
                format!("{base}.row.{}", field.key),
                UiNodeKind::Row(UiBox {
                    gap: 8.0,
                    children: vec![label, input],
                    ..UiBox::default()
                }),
            ));
        }
        let mut buttons = vec![UiNode::new(
            self.confirm_node_id(),
            UiNodeKind::Button(UiButton {
                label: UiBinding::text(self.confirm_label.clone()),
                action: UiAction::new(DIALOG_ACTION_CONFIRM),
                primary: true,
            }),
        )];
        if let Some(cancel) = &self.cancel_label {
            buttons.push(UiNode::new(
                self.cancel_node_id(),
                UiNodeKind::Button(UiButton {
                    label: UiBinding::text(cancel.clone()),
                    action: UiAction::new(DIALOG_ACTION_CANCEL),
                    primary: false,
                }),
            ));
        }
        children.push(UiNode::new(
            format!("{base}.buttons"),
            UiNodeKind::Row(UiBox {
                gap: 8.0,
                justify: UiJustify::Between,
                children: buttons,
                ..UiBox::default()
            }),
        ));
        PanelUi::new(UiNode::new(
            base,
            UiNodeKind::Column(UiBox {
                gap: 12.0,
                padding: 16.0,
                children,
                ..UiBox::default()
            }),
        ))
    }

    /// 要求自身を PanelUi として検証する。組み込みの `snowfairy.core` 名前空間で作る。
    pub fn validate_ui(&self) -> Result<(), String> {
        self.validate()
    }
}

/// 入力欄キー → 確定時の文字列。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogValues {
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

impl DialogValues {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.values.insert(key.into(), value.into());
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum DialogOutcome {
    Confirmed(DialogValues),
    Cancelled,
}

/// ダイアログの結果。`request_id` は [`DialogRequest::id`] と照合する。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogResult {
    pub request_id: String,
    #[serde(flatten)]
    pub outcome: DialogOutcome,
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
}
