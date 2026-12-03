use super::*;
use crate::features::id;

fn shortcut(key: &str) -> Shortcut {
    Shortcut {
        keystroke: key.into(),
        label: String::new(),
    }
}

#[test]
fn layers_replace_or_unbind_all_shortcuts_and_serialize() {
    let save: CommandId = id::COMMAND_SAVE_DOCUMENT.into();
    let mut registry = KeymapRegistry::bundled();
    let keys = |registry: &KeymapRegistry| {
        registry
            .bindings_for(&save)
            .iter()
            .map(|s| s.keystroke.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&registry), ["ctrl-s", "cmd-s"]);
    assert_eq!(registry.shortcut_for(&save).unwrap().keystroke, "ctrl-s");
    let preset = KeymapDefinition::new("extension.preset", [])
        .with_entry(
            save.clone(),
            KeymapEntry::Bindings(vec![shortcut("ctrl-alt-s"), shortcut("cmd-alt-s")]),
        )
        .with_entry(id::COMMAND_NEW_DOCUMENT, KeymapEntry::Unbind);
    let preset: KeymapDefinition =
        serde_json::from_str(&serde_json::to_string(&preset).unwrap()).unwrap();
    registry.register(preset).unwrap();
    let mut settings = KeymapSettings {
        preset: Some("extension.preset".into()),
        overrides: vec![],
    };
    registry.apply_settings(&settings);
    assert_eq!(keys(&registry), ["ctrl-alt-s", "cmd-alt-s"]);
    assert!(
        registry
            .bindings_for(&id::COMMAND_NEW_DOCUMENT.into())
            .is_empty()
    );
    assert_eq!(registry.shortcut_label(&save), "Ctrl Alt S");
    assert_eq!(
        registry
            .bindings_for(&id::COMMAND_OPEN_DOCUMENT.into())
            .len(),
        2
    );
    settings.overrides.push(KeymapOverride {
        command: save.as_str().into(),
        entry: KeymapEntry::Bindings(vec![shortcut("ctrl-shift-s"), shortcut("cmd-shift-s")]),
    });
    let settings: KeymapSettings =
        serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
    registry.apply_settings(&settings);
    assert_eq!(keys(&registry), ["ctrl-shift-s", "cmd-shift-s"]);
    assert_eq!(registry.shortcut_label(&save), "Ctrl Shift S");
    let mut settings = settings;
    settings.overrides[0].entry = KeymapEntry::Unbind;
    let settings: KeymapSettings =
        serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
    registry.apply_settings(&settings);
    assert!(keys(&registry).is_empty());
}

#[test]
fn active_keymap_falls_back_per_command() {
    let mut registry = KeymapRegistry::bundled();
    registry
        .register(KeymapDefinition::new(
            "vim-like",
            [KeyBindingDefinition::new(
                id::COMMAND_SAVE_DOCUMENT,
                "ctrl-w",
                "Ctrl W",
            )],
        ))
        .unwrap();
    assert!(registry.set_active(&KeymapId::new("vim-like")));
    assert_eq!(
        registry.shortcut_label(&CommandId::new(id::COMMAND_SAVE_DOCUMENT)),
        "Ctrl W"
    );
    assert_eq!(
        registry.shortcut_label(&CommandId::new(id::COMMAND_OPEN_DOCUMENT)),
        "Ctrl O"
    );
    assert_eq!(
        registry.shortcut_label(&CommandId::new("extension.unknown")),
        ""
    );
}

#[test]
fn legacy_devtool_override_applies_to_new_command() {
    let mut registry = KeymapRegistry::bundled();
    registry.apply_settings(&KeymapSettings {
        preset: None,
        overrides: vec![KeymapOverride {
            command: "snowfairy.command.dev.toggle-inspector".into(),
            entry: KeymapEntry::Bindings(vec![shortcut("ctrl-alt-d")]),
        }],
    });
    assert_eq!(
        registry.shortcut_label(&CommandId::new("snowfairy.command.dev.toggle-devtool")),
        "Ctrl Alt D"
    );
}

#[test]
fn settings_override_and_unbind_survive_preset_removal() {
    let mut registry = KeymapRegistry::bundled();
    let preset = KeymapId::new("extension.preset");
    registry
        .register(KeymapDefinition::new(
            preset.clone(),
            [KeyBindingDefinition::new(
                id::COMMAND_SAVE_DOCUMENT,
                "ctrl-p",
                "Ctrl P",
            )],
        ))
        .unwrap();
    let settings = KeymapSettings {
        preset: Some(preset.as_str().to_owned()),
        overrides: vec![
            KeymapOverride {
                command: id::COMMAND_SAVE_DOCUMENT.into(),
                entry: KeymapEntry::Bindings(vec![Shortcut {
                    keystroke: "ctrl-w".into(),
                    label: "Ctrl W".into(),
                }]),
            },
            KeymapOverride {
                command: id::COMMAND_OPEN_DOCUMENT.into(),
                entry: KeymapEntry::Unbind,
            },
        ],
    };
    let serialized = serde_json::to_string(&settings).unwrap();
    registry.apply_settings(&serde_json::from_str(&serialized).unwrap());
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_SAVE_DOCUMENT.into()),
        "Ctrl W"
    );
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_OPEN_DOCUMENT.into()),
        ""
    );
    assert!(registry.unregister(&preset));
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_SAVE_DOCUMENT.into()),
        "Ctrl W"
    );
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_OPEN_DOCUMENT.into()),
        ""
    );
    registry.apply_settings(&settings);
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_SAVE_DOCUMENT.into()),
        "Ctrl W"
    );
}

#[test]
fn unavailable_command_shortcut_is_not_presented_as_active() {
    let mut registry = KeymapRegistry::bundled();
    registry.apply_settings(&KeymapSettings {
        preset: Some("missing".into()),
        overrides: vec![KeymapOverride {
            command: "extension.missing".into(),
            entry: KeymapEntry::Bindings(vec![Shortcut {
                keystroke: "ctrl-k".into(),
                label: "Ctrl K".into(),
            }]),
        }],
    });
    assert_eq!(registry.shortcut_label(&"extension.missing".into()), "");
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_SAVE_DOCUMENT.into()),
        "Ctrl S"
    );
}

#[test]
fn lookup_formats_the_actual_keystroke() {
    let mut registry = KeymapRegistry::bundled();
    registry.apply_settings(&KeymapSettings {
        preset: None,
        overrides: vec![KeymapOverride {
            command: id::COMMAND_SAVE_DOCUMENT.into(),
            entry: KeymapEntry::Bindings(vec![Shortcut {
                keystroke: "ctrl-alt-s".into(),
                label: "F12".into(),
            }]),
        }],
    });
    assert_eq!(
        registry.shortcut_label(&id::COMMAND_SAVE_DOCUMENT.into()),
        "Ctrl Alt S"
    );
}
