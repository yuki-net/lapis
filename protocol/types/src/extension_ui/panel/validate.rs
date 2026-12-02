//! `PanelUi` の構造検証。ID の名前空間・一意性・参照の形だけを検査し、
//! 状態に実値が入っているかは描画時の機能側の責務にする。

use std::collections::BTreeSet;

use crate::extension_ui::CORE_OWNER;

use super::{
    MAX_PANEL_UI_DEPTH, MAX_PANEL_UI_NODES, PANEL_UI_SCHEMA, PanelUi, UiBinding, UiNode,
    UiNodeKind, UiValue,
};

pub(super) fn validate(panel: &PanelUi, owner: &str) -> Result<(), String> {
    if panel.schema != PANEL_UI_SCHEMA {
        return Err("未対応のパネル UI schema".into());
    }
    let mut ids = BTreeSet::new();
    let mut count = 0;
    walk(&panel.root, 0, owner, &mut ids, &mut count)
}

fn walk(
    node: &UiNode,
    depth: usize,
    owner: &str,
    ids: &mut BTreeSet<String>,
    count: &mut usize,
) -> Result<(), String> {
    if depth >= MAX_PANEL_UI_DEPTH {
        return Err("パネル UI の入れ子が深すぎます".into());
    }
    *count += 1;
    if *count > MAX_PANEL_UI_NODES {
        return Err("パネル UI のノードが多すぎます".into());
    }
    if !valid_identifier(node.id.as_str()) || !owned(node.id.as_str(), owner) {
        return Err(format!(
            "ノード ID が不正または提供元の名前空間外です: {}",
            node.id.as_str()
        ));
    }
    if !ids.insert(node.id.as_str().to_owned()) {
        return Err(format!("ノード ID が重複しています: {}", node.id.as_str()));
    }
    if let Some(visible) = &node.visible {
        validate_binding(visible, owner, BindingKind::Bool)?;
    }
    match &node.kind {
        UiNodeKind::Column(container) | UiNodeKind::Row(container) => {
            validate_dimensions(
                node,
                &[
                    container.gap,
                    container.padding,
                    container.padding_x,
                    container.padding_top,
                    container.padding_bottom,
                    container.margin_top,
                ],
            )?;
            for child in &container.children {
                walk(child, depth + 1, owner, ids, count)?;
            }
        }
        UiNodeKind::Split(split) => {
            if split.children.len() < 2 {
                return Err(format!(
                    "分割ノードの子は 2 個以上必要です: {}",
                    node.id.as_str()
                ));
            }
            for child in &split.children {
                walk(child, depth + 1, owner, ids, count)?;
            }
        }
        UiNodeKind::Text(text) => {
            if let Some(size) = text.size {
                validate_text_size(node, size)?;
            }
            validate_dimensions(node, &[text.margin_top])?;
            validate_binding(&text.value, owner, BindingKind::Text)?;
        }
        UiNodeKind::Button(button) => {
            validate_binding(&button.label, owner, BindingKind::Text)?;
            validate_action(button.action.as_str(), owner)?;
        }
        UiNodeKind::Input(input) => {
            validate_binding(&input.value, owner, BindingKind::InputText)?;
            if let Some(placeholder) = &input.placeholder {
                validate_binding(placeholder, owner, BindingKind::Text)?;
            }
            if let Some(action) = &input.action {
                validate_action(action.as_str(), owner)?;
            }
        }
        UiNodeKind::List(list) => {
            validate_dimensions(node, &[list.gap])?;
            validate_binding(&list.items, owner, BindingKind::Items)?;
            walk(&list.item, depth + 1, owner, ids, count)?;
        }
        UiNodeKind::Tree(tree) => {
            validate_dimensions(node, &[tree.gap, tree.indent])?;
            validate_binding(&tree.items, owner, BindingKind::Items)?;
            walk(&tree.item, depth + 1, owner, ids, count)?;
        }
        UiNodeKind::Form(form) => {
            validate_dimensions(node, &[form.gap])?;
            for child in &form.children {
                walk(child, depth + 1, owner, ids, count)?;
            }
        }
        UiNodeKind::Scroll(scroll) => {
            walk(&scroll.child, depth + 1, owner, ids, count)?;
        }
        UiNodeKind::Separator(separator) => {
            validate_dimensions(node, &[separator.spacing])?;
        }
    }
    Ok(())
}

fn validate_dimensions(node: &UiNode, values: &[f32]) -> Result<(), String> {
    if values
        .iter()
        .all(|value| value.is_finite() && (0.0..=4096.0).contains(value))
    {
        Ok(())
    } else {
        Err(format!(
            "パネル UI の寸法が範囲外です: {}",
            node.id.as_str()
        ))
    }
}

fn validate_text_size(node: &UiNode, size: f32) -> Result<(), String> {
    if size.is_finite() && (1.0..=128.0).contains(&size) {
        Ok(())
    } else {
        Err(format!(
            "パネル UI の文字サイズが範囲外です: {}",
            node.id.as_str()
        ))
    }
}

#[derive(Clone, Copy)]
enum BindingKind {
    Text,
    /// 入力欄の現在値。空文字は placeholder 表示のために許す。
    InputText,
    Bool,
    Items,
}

fn validate_binding(binding: &UiBinding, owner: &str, kind: BindingKind) -> Result<(), String> {
    match binding {
        UiBinding::Literal { value } => match (kind, value) {
            (BindingKind::Text, UiValue::Text(text)) if text.trim().is_empty() => {
                Err("表示テキストが空です".into())
            }
            (BindingKind::Text | BindingKind::InputText, UiValue::Text(_)) => Ok(()),
            (BindingKind::Bool, UiValue::Bool(_)) => Ok(()),
            (BindingKind::Items, UiValue::Items(_)) => Ok(()),
            _ => Err("バインディングの値の型が用途と一致しません".into()),
        },
        UiBinding::State { key } | UiBinding::Item { key } => {
            if valid_identifier(key) {
                Ok(())
            } else {
                Err(format!("バインディングのキーが不正です: {key}"))
            }
        }
    }
    .map_err(|error: String| format!("{error}（提供元: {owner}）"))
}

fn validate_action(action: &str, owner: &str) -> Result<(), String> {
    if !valid_identifier(action) || !owned(action, owner) {
        return Err(format!(
            "アクション名が不正または提供元の名前空間外です: {action}"
        ));
    }
    Ok(())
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
