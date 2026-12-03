use super::*;

#[test]
fn builtin_declarations_are_consistent() {
    validate().expect("組み込み宣言は整合している");
}

#[test]
fn every_menu_item_has_a_command_or_is_an_explicit_placeholder() {
    for item in MENU_ITEMS {
        assert!(!item.id.is_empty());
        assert!(!item.label.is_empty());
        if item.command.is_none() {
            assert!(
                matches!(
                    item.id,
                    "open-recent"
                        | "command-palette"
                        | "switch-window"
                        | "keyboard-shortcuts"
                        | "documentation"
                        | "about"
                ),
                "{}",
                item.id
            );
        }
    }
}

#[test]
fn zone_toggle_commands_resolve_to_the_panel_icon() {
    for id in [
        crate::ids::COMMAND_TOGGLE_LEFT_ZONE,
        crate::ids::COMMAND_TOGGLE_BOTTOM_ZONE,
        crate::ids::COMMAND_TOGGLE_RIGHT_ZONE,
    ] {
        let icon = find_command(id).unwrap().icon;
        assert_eq!(
            client_ui_kit::components::IconName::for_tool(icon),
            client_ui_kit::components::IconName::PanelLeft,
            "{id}"
        );
    }
}

#[test]
fn tab_context_exposes_customization_entries() {
    for action in [
        TabContextAction::Customize,
        TabContextAction::CustomShortcut,
    ] {
        let item = TAB_CONTEXT_ITEMS
            .iter()
            .find(|item| item.action == Some(action))
            .expect("カスタマイズ項目がある");
        assert!(item.label.starts_with("tab.context."));
    }
}

#[test]
fn command_shortcuts_are_unique_per_command_and_keep_declared_order() {
    let save = find_command(crate::ids::COMMAND_SAVE_DOCUMENT).unwrap();
    assert_eq!(save.shortcuts, ["ctrl-s", "cmd-s"]);
    let redo = find_command(crate::ids::COMMAND_REDO).unwrap();
    assert_eq!(redo.shortcuts, ["ctrl-y", "cmd-shift-z"]);
}
