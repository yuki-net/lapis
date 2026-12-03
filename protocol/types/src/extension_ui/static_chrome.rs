//! パネル外 UI の公開宣言。組み込み機能と外部拡張が同じ型・同じ検証を通る。
//!
//! `snowfairy.extension.chrome` は独立した版付き契約として配る。旧クライアントは
//! この項目を知らないため無視でき、宣言の追加で既存の contributions / views
//! 契約を壊さない。

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::extension_ui::{
    ChromeItemDeclaration, ChromeSlotSource, CommandDeclaration, MenuDeclaration,
    MenuItemDeclaration,
};

pub const STATIC_CHROME_CONTRACT: &str = "snowfairy.extension.chrome";
pub const STATIC_CHROME_VERSION: &str = "1.0.0";
pub const CORE_OWNER: &str = "snowfairy.core";

/// `snowfairy.core` が所有するメニュー。拡張はこの menu へ項目を追加できる。
pub const CORE_MENUS: &[&str] = &["file", "edit", "view", "window", "help"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticChrome {
    pub schema: u32,
    #[serde(default)]
    pub commands: Vec<CommandDeclaration>,
    #[serde(default)]
    pub items: Vec<ChromeItemDeclaration>,
    #[serde(default)]
    pub menus: Vec<MenuDeclaration>,
    #[serde(default)]
    pub menu_items: Vec<MenuItemDeclaration>,
}

impl StaticChrome {
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
            && self.items.is_empty()
            && self.menus.is_empty()
            && self.menu_items.is_empty()
    }

    /// 提供元 ID に束縛して検証する。
    ///
    /// 外部拡張の ID・メニューは提供元の名前空間に限定する。組み込み
    /// （`snowfairy.core`）だけは既存の `snowfairy.command.*` を維持するため名前空間
    /// 制約を外し、代わりに検証側の重複検査で一意性を保証する。
    pub fn validate(&self, owner: &str) -> Result<(), String> {
        if self.schema != 1 {
            return Err("未対応のパネル外宣言 schema".into());
        }
        if self.commands.len() > 256 || self.items.len() > 128 || self.menu_items.len() > 256 {
            return Err("パネル外宣言が多すぎます".into());
        }
        let core = owner == CORE_OWNER;
        if !core && !self.menus.is_empty() {
            // ルートメニューの追加は描画側の動的メニュー対応（Stage 3）まで許可しない。
            return Err("外部拡張はルートメニューを宣言できません".into());
        }
        let owned = |id: &str| {
            core || (id.starts_with(owner) && id.as_bytes().get(owner.len()) == Some(&b'.'))
        };
        let mut commands = BTreeSet::new();
        for command in &self.commands {
            command.validate()?;
            if !owned(command.id.as_str()) || !commands.insert(command.id.as_str()) {
                return Err(format!(
                    "コマンド宣言の ID が不正または重複しています: {}",
                    command.id.as_str()
                ));
            }
        }
        let mut menus = BTreeSet::new();
        for menu in &self.menus {
            if !owned(&menu.id)
                || !menus.insert(menu.id.as_str())
                || menu.label.as_str().is_empty()
                || menu.icon.as_str().is_empty()
            {
                return Err(format!(
                    "メニュー宣言が不正または重複しています: {}",
                    menu.id
                ));
            }
        }
        let known_menu = |menu: &str| menus.contains(menu) || CORE_MENUS.contains(&menu);
        let mut item_ids = BTreeSet::new();
        for item in &self.items {
            if !owned(&item.id) || !item_ids.insert(item.id.as_str()) {
                return Err(format!(
                    "バー項目の ID が不正または重複しています: {}",
                    item.id
                ));
            }
            if matches!(item.source, ChromeSlotSource::Custom(_)) {
                return Err(format!(
                    "バー項目の Custom 供給元は宣言できません: {}",
                    item.id
                ));
            }
            if let Some(command) = item.source.command()
                && !commands.contains(command.as_str())
            {
                return Err(format!(
                    "バー項目のコマンドがありません: {}",
                    command.as_str()
                ));
            }
        }
        let mut menu_item_ids = BTreeSet::new();
        for item in &self.menu_items {
            if !owned(&item.id)
                || !menu_item_ids.insert(format!("{}/{}", item.menu, item.id))
                || !known_menu(&item.menu)
                || item.label.as_str().is_empty()
                || item
                    .command
                    .as_ref()
                    .is_some_and(|command| !commands.contains(command.as_str()))
            {
                return Err(format!(
                    "メニュー項目の宣言が不正または重複しています: {}",
                    item.id
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_ui::{
        ChromeItemVisibility, ChromeRegion, ChromeSlotSource, ChromeSurface,
    };

    fn command(id: &str) -> CommandDeclaration {
        CommandDeclaration::new(id, "menu.file.save", "save", 0)
    }

    fn chrome() -> StaticChrome {
        StaticChrome {
            schema: 1,
            commands: vec![command("dev.example.one.save")],
            items: vec![ChromeItemDeclaration {
                id: "dev.example.one.save-button".into(),
                source: ChromeSlotSource::Command("dev.example.one.save".into()),
                surface: ChromeSurface::TopBar,
                region: ChromeRegion::End,
                order: 0,
                visibility: ChromeItemVisibility::Always,
            }],
            menus: Vec::new(),
            menu_items: vec![MenuItemDeclaration {
                id: "dev.example.one.menu-save".into(),
                menu: "file".into(),
                label: "menu.file.save".into(),
                command: Some("dev.example.one.save".into()),
                order: 0,
                separator_before: false,
                shortcut_hint: None,
                icon: None,
                indent: 0,
                selected: false,
                visibility: Default::default(),
                enabled: Default::default(),
            }],
        }
    }

    #[test]
    fn extension_ids_stay_in_their_owner_namespace() {
        let valid = chrome();
        assert!(valid.validate("dev.example.one").is_ok());
        assert!(valid.validate("dev.example.two").is_err());
        let mut foreign = chrome();
        foreign.commands[0].id = "snowfairy.command.save".into();
        foreign.items[0].source = ChromeSlotSource::Command("snowfairy.command.save".into());
        foreign.menu_items[0].command = Some("snowfairy.command.save".into());
        assert!(foreign.validate("dev.example.one").is_err());
    }

    #[test]
    fn references_and_duplicates_are_rejected_at_registration() {
        let mut duplicate = chrome();
        duplicate.commands.push(command("dev.example.one.save"));
        assert!(duplicate.validate("dev.example.one").is_err());

        let mut missing = chrome();
        missing.items[0].source = ChromeSlotSource::Command("dev.example.one.missing".into());
        assert!(missing.validate("dev.example.one").is_err());

        let mut unknown_menu = chrome();
        unknown_menu.menu_items[0].menu = "other".into();
        assert!(unknown_menu.validate("dev.example.one").is_err());

        let mut empty_icon = chrome();
        empty_icon.commands[0].icon = "".into();
        assert!(empty_icon.validate("dev.example.one").is_err());

        let mut root_menu = chrome();
        root_menu.menus.push(MenuDeclaration {
            id: "dev.example.one.tools".into(),
            label: "menu.file".into(),
            icon: "plug".into(),
            order: 0,
        });
        assert!(root_menu.validate("dev.example.one").is_err());
    }

    #[test]
    fn core_declarations_keep_the_existing_command_namespace() {
        let core = StaticChrome {
            schema: 1,
            commands: vec![command("snowfairy.command.save-document")],
            ..Default::default()
        };
        assert!(core.validate(CORE_OWNER).is_ok());
        assert!(core.validate("dev.example.one").is_err());
    }

    #[test]
    fn custom_chrome_items_cannot_be_declared() {
        let mut chrome = chrome();
        chrome.items[0].source = ChromeSlotSource::Custom("chrome.custom.1".into());
        assert!(chrome.validate("dev.example.one").is_err());
    }
}
