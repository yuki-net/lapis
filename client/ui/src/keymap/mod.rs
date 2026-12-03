use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub(crate) mod gpui;

pub use self::gpui::apply_keymap_settings;

/// Preset の追加後も全 Window の Binding と表示を同時に更新する。
pub fn register_preset(cx: &mut ::gpui::App, preset: KeymapDefinition) -> Result<(), String> {
    if KeymapRegistry::active(cx)
        .definitions
        .contains_key(&preset.id)
    {
        return Err(format!("Preset は登録済みです: {}", preset.id.as_str()));
    }
    self::gpui::update_keymap(cx, |registry| {
        let _ = registry.register(preset);
    })
}

pub fn unregister_preset(cx: &mut ::gpui::App, id: &KeymapId) -> Result<(), String> {
    self::gpui::update_keymap(cx, |registry| {
        registry.unregister(id);
    })
}

use protocol_types::extension_ui::{CommandId, KeymapId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBindingDefinition {
    pub command: CommandId,
    pub keystroke: String,
    pub label: String,
}

impl KeyBindingDefinition {
    pub fn new(
        command: impl Into<CommandId>,
        keystroke: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            command: command.into(),
            keystroke: keystroke.into(),
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct KeymapDefinition {
    pub id: KeymapId,
    bindings: BTreeMap<CommandId, KeymapEntry>,
}

impl KeymapDefinition {
    pub fn new(
        id: impl Into<KeymapId>,
        bindings: impl IntoIterator<Item = KeyBindingDefinition>,
    ) -> Self {
        let mut result = Self {
            id: id.into(),
            bindings: BTreeMap::new(),
        };
        for binding in bindings {
            let entry = result
                .bindings
                .entry(binding.command)
                .or_insert_with(|| KeymapEntry::Bindings(Vec::new()));
            if let KeymapEntry::Bindings(shortcuts) = entry {
                shortcuts.push(Shortcut {
                    keystroke: binding.keystroke,
                    label: binding.label,
                });
            }
        }
        result
    }

    pub fn with_entry(mut self, command: impl Into<CommandId>, entry: KeymapEntry) -> Self {
        self.bindings.insert(command.into(), entry);
        self
    }

    fn binding(&self, command: &CommandId) -> Option<&KeymapEntry> {
        self.bindings.get(command)
    }
}

#[derive(Clone)]
pub struct KeymapRegistry {
    fallback: KeymapId,
    active: KeymapId,
    definitions: BTreeMap<KeymapId, KeymapDefinition>,
    overrides: BTreeMap<CommandId, KeymapEntry>,
}

impl ::gpui::Global for KeymapRegistry {}

impl Default for KeymapRegistry {
    fn default() -> Self {
        Self::bundled()
    }
}

/// 保存先に依存しない利用者の選択。Preset 本体は含めない。
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeymapSettings {
    pub preset: Option<String>,
    pub overrides: Vec<KeymapOverride>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeymapOverride {
    pub command: String,
    pub entry: KeymapEntry,
}

/// Entry がない場合は下位層を継承する。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "bindings", rename_all = "snake_case")]
pub enum KeymapEntry {
    Unbind,
    Bindings(Vec<Shortcut>),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Shortcut {
    pub keystroke: String,
    /// 互換用の表示値。表示時は keystroke から再生成する。
    pub label: String,
}

impl KeymapRegistry {
    pub(crate) fn binding_layer(&self, command: &CommandId) -> u8 {
        if self.overrides.contains_key(command) {
            2
        } else if self.active != self.fallback
            && self
                .definitions
                .get(&self.active)
                .and_then(|map| map.binding(command))
                .is_some()
        {
            1
        } else {
            0
        }
    }
    pub fn active(cx: &mut ::gpui::App) -> &Self {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.global::<Self>()
    }
    pub(crate) fn default_binding(&self, command: &CommandId) -> Option<&KeymapEntry> {
        self.definitions
            .get(&self.fallback)
            .and_then(|map| map.binding(command))
    }

    pub fn bundled() -> Self {
        // 既定ショートカットはコアコマンド宣言を唯一の正本にする。
        let builtin = client_shell::chrome::declaration::builtin_chrome();
        let fallback = KeymapDefinition::new(
            "snowfairy.default-keymap",
            builtin.commands.iter().flat_map(|command| {
                command.shortcuts.iter().map(move |shortcut| {
                    KeyBindingDefinition::new(
                        command.id.as_str(),
                        shortcut.as_str(),
                        shortcut.as_str(),
                    )
                })
            }),
        );
        let id = fallback.id.clone();
        Self {
            fallback: id.clone(),
            active: id.clone(),
            definitions: [(id, fallback)].into_iter().collect(),
            overrides: BTreeMap::new(),
        }
    }

    fn register(&mut self, definition: KeymapDefinition) -> Result<(), KeymapId> {
        if self.definitions.contains_key(&definition.id) {
            return Err(definition.id);
        }
        self.definitions.insert(definition.id.clone(), definition);
        Ok(())
    }

    #[cfg(test)]
    fn set_active(&mut self, keymap: &KeymapId) -> bool {
        if !self.definitions.contains_key(keymap) {
            return false;
        }
        self.active = keymap.clone();
        true
    }

    pub fn bindings_for(&self, command: &CommandId) -> &[Shortcut] {
        let entry = self
            .overrides
            .get(command)
            .or_else(|| {
                self.definitions
                    .get(&self.active)
                    .and_then(|map| map.binding(command))
            })
            .or_else(|| self.default_binding(command));
        match entry {
            Some(KeymapEntry::Bindings(bindings)) => bindings,
            _ => &[],
        }
    }

    pub fn shortcut_for(&self, command: &CommandId) -> Option<&Shortcut> {
        if self.default_binding(command).is_none()
            && !client_shell::chrome::declaration::is_invoke_command(command.as_str())
        {
            return None;
        }
        self.bindings_for(command).first()
    }

    /// 未登録の Preset は既定に戻し、override は保持する。
    pub(crate) fn apply_settings(&mut self, settings: &KeymapSettings) {
        self.active = settings
            .preset
            .as_deref()
            .map(KeymapId::new)
            .filter(|id| self.definitions.contains_key(id))
            .unwrap_or_else(|| self.fallback.clone());
        self.overrides = settings
            .overrides
            .iter()
            .map(|entry| {
                let command = match entry.command.as_str() {
                    "snowfairy.command.dev.toggle-inspector" => {
                        "snowfairy.command.dev.toggle-devtool"
                    }
                    _ => entry.command.as_str(),
                };
                (CommandId::new(command), entry.entry.clone())
            })
            .collect();
    }

    fn unregister(&mut self, id: &KeymapId) -> bool {
        if *id == self.fallback {
            return false;
        }
        let removed = self.definitions.remove(id).is_some();
        if self.active == *id {
            self.active = self.fallback.clone();
        }
        removed
    }

    pub fn shortcut_label(&self, command: &CommandId) -> String {
        self.shortcut_for(command)
            .map(|binding| {
                binding
                    .keystroke
                    .split_whitespace()
                    .map(|stroke| {
                        stroke
                            .split('-')
                            .map(|part| match part {
                                "ctrl" => "Ctrl".to_owned(),
                                "alt" => "Alt".to_owned(),
                                "shift" => "Shift".to_owned(),
                                "cmd" => "Cmd".to_owned(),
                                _ if part.len() == 1
                                    || part.starts_with('f')
                                        && part[1..].chars().all(|c| c.is_ascii_digit()) =>
                                {
                                    part.to_uppercase()
                                }
                                _ => {
                                    let mut chars = part.chars();
                                    chars
                                        .next()
                                        .map(|c| {
                                            c.to_uppercase().collect::<String>() + chars.as_str()
                                        })
                                        .unwrap_or_default()
                                }
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
