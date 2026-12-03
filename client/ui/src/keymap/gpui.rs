use crate::app::*;
use crate::features::command_search::{
    SearchBackspace, SearchConfirm, SearchDelete, SearchDismiss, SearchEnd, SearchHome, SearchLeft,
    SearchNext, SearchPrevious, SearchRight, SearchSelectAll,
};
use ::gpui::{App, KeyBinding};

/// GPUI の version を記録し、他の登録元の Binding を消さない。
struct BindingVersion(gpui::KeymapVersion);
impl gpui::Global for BindingVersion {}

pub(crate) fn bind_keys(cx: &mut App) {
    let registry = cx.default_global::<crate::keymap::KeymapRegistry>().clone();
    let bindings = resolved_bindings(&registry).expect("組み込み Keymap は有効");
    cx.bind_keys(bindings);
    let version = cx.key_bindings().borrow().version();
    cx.set_global(BindingVersion(version));
}

/// 設定を検証してから、内部入力を含む Binding を再登録する。
pub fn apply_keymap_settings(
    cx: &mut App,
    settings: &crate::keymap::KeymapSettings,
) -> Result<(), String> {
    update_keymap(cx, |registry| registry.apply_settings(settings))
}

pub(crate) fn update_keymap(
    cx: &mut App,
    update: impl FnOnce(&mut crate::keymap::KeymapRegistry),
) -> Result<(), String> {
    let mut registry = cx.default_global::<crate::keymap::KeymapRegistry>().clone();
    update(&mut registry);
    let bindings = resolved_bindings(&registry)?;
    let current = cx.key_bindings().borrow().version();
    if cx
        .try_global::<BindingVersion>()
        .is_none_or(|version| version.0 != current)
    {
        return Err("他の登録元が Key Binding を変更したため再適用できません".into());
    }
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    let version = cx.key_bindings().borrow().version();
    cx.set_global(BindingVersion(version));
    cx.set_global(registry);
    Ok(())
}

fn resolved_bindings(registry: &crate::keymap::KeymapRegistry) -> Result<Vec<KeyBinding>, String> {
    let mut bindings = Vec::new();
    let mut presets = Vec::new();
    let mut overrides = Vec::new();
    let mut split_defaults = std::collections::HashSet::new();
    macro_rules! command_binding {
        ($primary:expr, $action:expr, $context:expr, $id:expr) => {{
            let id = protocol_types::extension_ui::CommandId::new($id);
            let resolved = registry.bindings_for(&id);
            let layer = registry.binding_layer(&id);
            if !$primary { split_defaults.insert(id.clone()); }
            if layer == 0 {
                let defaults = if $primary {
                    if split_defaults.contains(&id) { &resolved[..resolved.len().min(1)] } else { resolved }
                } else {
                    &resolved[resolved.len().min(1)..]
                };
                for binding in defaults { bindings.push(KeyBinding::new(&binding.keystroke, $action, $context)); }
            } else if $primary {
                for binding in resolved {
                    if binding.keystroke.trim().is_empty()
                        || binding
                            .keystroke
                            .split_whitespace()
                            .any(|key| gpui::Keystroke::parse(key).is_err())
                    {
                        return Err(format!("無効なショートカット: {}", binding.keystroke));
                    }
                    let target = if layer == 1 { &mut presets } else { &mut overrides };
                    target.push(KeyBinding::new(&binding.keystroke, $action, $context));
                }
            }
        }};
    }
    bindings.push(KeyBinding::new("backspace", Backspace, Some("Editor")));
    bindings.push(KeyBinding::new("delete", Delete, Some("Editor")));
    bindings.push(KeyBinding::new("left", Left, Some("Editor")));
    bindings.push(KeyBinding::new("right", Right, Some("Editor")));
    bindings.push(KeyBinding::new("shift-left", SelectLeft, Some("Editor")));
    bindings.push(KeyBinding::new("shift-right", SelectRight, Some("Editor")));
    bindings.push(KeyBinding::new("cmd-a", SelectAll, Some("Editor")));
    bindings.push(KeyBinding::new("ctrl-a", SelectAll, Some("Editor")));
    bindings.push(KeyBinding::new("cmd-v", Paste, Some("Editor")));
    bindings.push(KeyBinding::new("ctrl-v", Paste, Some("Editor")));
    bindings.push(KeyBinding::new("cmd-c", Copy, Some("Editor")));
    bindings.push(KeyBinding::new("ctrl-c", Copy, Some("Editor")));
    bindings.push(KeyBinding::new("cmd-x", Cut, Some("Editor")));
    bindings.push(KeyBinding::new("ctrl-x", Cut, Some("Editor")));
    bindings.push(KeyBinding::new("home", Home, Some("Editor")));
    bindings.push(KeyBinding::new("end", End, Some("Editor")));
    bindings.push(KeyBinding::new("enter", Enter, Some("Editor")));
    let editor_input_end = bindings.len();
    command_binding!(
        false,
        Open,
        None,
        crate::features::id::COMMAND_OPEN_DOCUMENT
    );
    command_binding!(
        true,
        Open,
        Some("!Terminal"),
        crate::features::id::COMMAND_OPEN_DOCUMENT
    );
    command_binding!(
        false,
        Save,
        None,
        crate::features::id::COMMAND_SAVE_DOCUMENT
    );
    command_binding!(
        true,
        Save,
        Some("!Terminal"),
        crate::features::id::COMMAND_SAVE_DOCUMENT
    );
    command_binding!(
        true,
        SaveAs,
        Some("!Terminal"),
        crate::features::id::COMMAND_SAVE_AS
    );
    command_binding!(false, New, None, crate::features::id::COMMAND_NEW_DOCUMENT);
    command_binding!(
        true,
        New,
        Some("!Terminal"),
        crate::features::id::COMMAND_NEW_DOCUMENT
    );
    command_binding!(
        false,
        Undo,
        Some("Editor"),
        crate::features::id::COMMAND_UNDO
    );
    command_binding!(
        true,
        Undo,
        Some("Editor"),
        crate::features::id::COMMAND_UNDO
    );
    command_binding!(
        false,
        Redo,
        Some("Editor"),
        crate::features::id::COMMAND_REDO
    );
    command_binding!(
        true,
        Redo,
        Some("Editor"),
        crate::features::id::COMMAND_REDO
    );
    command_binding!(
        false,
        Find,
        Some("Editor"),
        crate::features::id::COMMAND_FIND
    );
    command_binding!(
        true,
        Find,
        Some("Editor"),
        crate::features::id::COMMAND_FIND
    );
    command_binding!(
        true,
        FindWorkspace,
        Some("!Terminal"),
        crate::features::id::COMMAND_FIND_WORKSPACE
    );
    command_binding!(
        false,
        FindNext,
        Some("Editor"),
        crate::features::id::COMMAND_FIND_NEXT
    );
    command_binding!(
        true,
        FindNext,
        Some("Editor"),
        crate::features::id::COMMAND_FIND_NEXT
    );
    command_binding!(
        false,
        ShowCommands,
        None,
        crate::features::id::COMMAND_SHOW_COMMANDS
    );
    command_binding!(
        true,
        ShowCommands,
        Some("!Terminal"),
        crate::features::id::COMMAND_SHOW_COMMANDS
    );
    let quick_search_start = bindings.len();
    bindings.push(KeyBinding::new(
        "backspace",
        SearchBackspace,
        Some("QuickSearch"),
    ));
    bindings.push(KeyBinding::new("delete", SearchDelete, Some("QuickSearch")));
    bindings.push(KeyBinding::new("left", SearchLeft, Some("QuickSearch")));
    bindings.push(KeyBinding::new("right", SearchRight, Some("QuickSearch")));
    bindings.push(KeyBinding::new(
        "cmd-a",
        SearchSelectAll,
        Some("QuickSearch"),
    ));
    bindings.push(KeyBinding::new(
        "ctrl-a",
        SearchSelectAll,
        Some("QuickSearch"),
    ));
    bindings.push(KeyBinding::new("home", SearchHome, Some("QuickSearch")));
    bindings.push(KeyBinding::new("end", SearchEnd, Some("QuickSearch")));
    bindings.push(KeyBinding::new("up", SearchPrevious, Some("QuickSearch")));
    bindings.push(KeyBinding::new("down", SearchNext, Some("QuickSearch")));
    bindings.push(KeyBinding::new("enter", SearchConfirm, Some("QuickSearch")));
    bindings.push(KeyBinding::new(
        "escape",
        SearchDismiss,
        Some("QuickSearch"),
    ));
    let quick_search_end = bindings.len();
    bindings.push(KeyBinding::new("escape", Dismiss, Some("!Terminal")));
    command_binding!(
        true,
        TogglePreview,
        Some("!Terminal"),
        crate::features::id::COMMAND_TOGGLE_PREVIEW
    );
    command_binding!(
        true,
        ToggleBottomZone,
        Some("!Terminal"),
        crate::features::id::COMMAND_TOGGLE_BOTTOM_ZONE
    );
    command_binding!(
        true,
        ToggleLeftZone,
        Some("!Terminal"),
        crate::features::id::COMMAND_TOGGLE_LEFT_ZONE
    );
    command_binding!(
        true,
        ToggleRightZone,
        Some("!Terminal"),
        crate::features::id::COMMAND_TOGGLE_RIGHT_ZONE
    );
    command_binding!(false, Quit, None, crate::features::id::COMMAND_QUIT);
    command_binding!(
        true,
        Quit,
        Some("!Terminal"),
        crate::features::id::COMMAND_QUIT
    );
    let builtin = client_shell::chrome::declaration::builtin_chrome();
    for command in builtin.commands.iter().filter(|command| command.invoke) {
        let id = command.id.as_str();
        for binding in registry.bindings_for(&id.into()) {
            if binding.keystroke.trim().is_empty()
                || binding
                    .keystroke
                    .split_whitespace()
                    .any(|key| gpui::Keystroke::parse(key).is_err())
            {
                return Err(format!("無効なショートカット: {}", binding.keystroke));
            }
            let target = if registry.binding_layer(&id.into()) == 1 {
                &mut presets
            } else {
                &mut overrides
            };
            target.push(KeyBinding::new(
                &binding.keystroke,
                InvokeCommand(id.to_owned()),
                Some("!Terminal"),
            ));
        }
    }
    // 同じキーへの設定が内部入力を奪わないよう、衝突した入力だけ最後に置く。
    let mut protected = Vec::new();
    for index in (quick_search_start..quick_search_end)
        .rev()
        .chain((0..editor_input_end).rev())
    {
        if presets
            .iter()
            .chain(&overrides)
            .any(|binding| binding.keystrokes() == bindings[index].keystrokes())
        {
            protected.push(bindings.remove(index));
        }
    }
    bindings.extend(presets);
    bindings.extend(overrides);
    bindings.extend(protected.into_iter().rev());
    Ok(bindings)
}

#[cfg(test)]
mod keymap_tests;
