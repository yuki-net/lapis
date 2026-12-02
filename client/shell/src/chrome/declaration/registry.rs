//! 組み込みと外部拡張のパネル外宣言を一つに解決するレジストリ。

use std::collections::BTreeSet;

use types::extension_ui::{
    ChromeItemDeclaration, ChromeRegion, ChromeSurface, CommandDeclaration, CommandId,
    MenuDeclaration, MenuItemDeclaration, StaticChrome,
};

use super::{CORE_OWNER, builtin_chrome, find_command};

/// 1 Window が表示に使う宣言のスナップショット。
///
/// 組み込み宣言を土台にし、拡張宣言は丸ごと差し替える。追加だけを繰り返すと
/// 停止した拡張の項目が残るため、更新は常に builtin + 現在の稼働分で作り直す。
#[derive(Clone, Debug)]
pub struct ChromeRegistry {
    commands: Vec<CommandDeclaration>,
    items: Vec<ChromeItemDeclaration>,
    menus: Vec<MenuDeclaration>,
    menu_items: Vec<MenuItemDeclaration>,
    /// バー項目の提供元。コアと拡張を描画側で分けるために使う。
    item_owners: std::collections::BTreeMap<String, String>,
    /// メニュー項目の提供元。外部拡張の未実装コマンドを描画しないために使う。
    menu_item_owners: std::collections::BTreeMap<String, String>,
}

impl Default for ChromeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ChromeRegistry {
    pub fn new() -> Self {
        Self::from_parts(builtin_chrome().clone(), &[])
            .expect("組み込みのパネル外宣言は整合している")
    }

    /// 稼働中の拡張宣言を反映する。不正な宣言はレジストリを壊さず拒否する。
    pub fn replace_extensions<'a>(
        &mut self,
        declarations: impl IntoIterator<Item = (&'a str, &'a StaticChrome)>,
    ) -> Result<(), String> {
        let next = Self::from_parts(
            builtin_chrome().clone(),
            &declarations
                .into_iter()
                .map(|(owner, chrome)| (owner.to_owned(), chrome.clone()))
                .collect::<Vec<_>>(),
        )?;
        *self = next;
        Ok(())
    }

    fn from_parts(
        builtin: StaticChrome,
        extensions: &[(String, StaticChrome)],
    ) -> Result<Self, String> {
        builtin.validate(CORE_OWNER)?;
        let mut commands = builtin.commands;
        let mut items = builtin.items;
        let mut menus = builtin.menus;
        let mut menu_items = builtin.menu_items;
        let mut command_ids = commands
            .iter()
            .map(|command| command.id.clone())
            .collect::<BTreeSet<_>>();
        let mut item_ids = items
            .iter()
            .map(|item| item.id.clone())
            .collect::<BTreeSet<_>>();
        let mut menu_ids = menus
            .iter()
            .map(|menu| menu.id.clone())
            .collect::<BTreeSet<_>>();
        let mut menu_item_ids = menu_items
            .iter()
            .map(|item| format!("{}/{}", item.menu, item.id))
            .collect::<BTreeSet<_>>();
        let mut item_owners = items
            .iter()
            .map(|item| (item.id.clone(), CORE_OWNER.to_owned()))
            .collect::<std::collections::BTreeMap<_, _>>();
        let mut menu_item_owners = menu_items
            .iter()
            .map(|item| (format!("{}/{}", item.menu, item.id), CORE_OWNER.to_owned()))
            .collect::<std::collections::BTreeMap<_, _>>();
        for (owner, chrome) in extensions {
            chrome.validate(owner)?;
            for command in &chrome.commands {
                if !command_ids.insert(command.id.clone()) {
                    return Err(format!(
                        "パネル外コマンド ID が重複しています: {}",
                        command.id.as_str()
                    ));
                }
                commands.push(command.clone());
            }
            for item in &chrome.items {
                if !item_ids.insert(item.id.clone()) {
                    return Err(format!("パネル外バー項目 ID が重複しています: {}", item.id));
                }
                item_owners.insert(item.id.clone(), owner.clone());
                items.push(item.clone());
            }
            for menu in &chrome.menus {
                if !menu_ids.insert(menu.id.clone()) {
                    return Err(format!("パネル外メニュー ID が重複しています: {}", menu.id));
                }
                menus.push(menu.clone());
            }
            for item in &chrome.menu_items {
                let key = format!("{}/{}", item.menu, item.id);
                if !menu_item_ids.insert(key.clone()) {
                    return Err(format!(
                        "パネル外メニュー項目 ID が重複しています: {}",
                        item.id
                    ));
                }
                menu_item_owners.insert(key, owner.clone());
                menu_items.push(item.clone());
            }
        }
        Ok(Self {
            commands,
            items,
            menus,
            menu_items,
            item_owners,
            menu_item_owners,
        })
    }

    pub fn command(&self, id: &str) -> Option<&CommandDeclaration> {
        self.commands
            .iter()
            .find(|command| command.id.as_str() == id)
    }

    pub fn commands(&self) -> impl Iterator<Item = &CommandDeclaration> {
        self.commands.iter()
    }

    /// 利用者の並び順を先に適用し、宣言に無い ID は無視する。
    pub fn items(
        &self,
        surface: ChromeSurface,
        region: ChromeRegion,
        order: &[CommandId],
    ) -> Vec<&ChromeItemDeclaration> {
        let mut items = self
            .items
            .iter()
            .filter(|item| item.surface == surface && item.region == region)
            // 外部拡張コマンドの実行経路ができるまでは、押しても動かない項目を出さない。
            .filter(|item| {
                item.source
                    .command()
                    .is_none_or(|command| find_command(command.as_str()).is_some())
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|item| {
            (
                item.source
                    .command()
                    .and_then(|command| order.iter().position(|candidate| candidate == command))
                    .unwrap_or(usize::MAX),
                item.order,
            )
        });
        items
    }

    /// 拡張が追加した項目。コア項目は ChromeState が利用者配置を持つため除く。
    pub fn extension_items(
        &self,
        surface: ChromeSurface,
        region: ChromeRegion,
    ) -> Vec<&ChromeItemDeclaration> {
        let mut items = self
            .items
            .iter()
            .filter(|item| item.surface == surface && item.region == region)
            .filter(|item| {
                self.item_owners
                    .get(&item.id)
                    .is_some_and(|owner| owner != CORE_OWNER)
            })
            .filter(|item| {
                item.source
                    .command()
                    .is_none_or(|command| find_command(command.as_str()).is_some())
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|item| item.order);
        items
    }

    pub fn menus(&self) -> Vec<&MenuDeclaration> {
        let mut menus = self.menus.iter().collect::<Vec<_>>();
        menus.sort_by_key(|menu| menu.order);
        menus
    }

    pub fn menu(&self, id: &str) -> Option<&MenuDeclaration> {
        self.menus.iter().find(|menu| menu.id == id)
    }

    pub fn menu_items(&self, menu: &str) -> Vec<&MenuItemDeclaration> {
        let mut items = self
            .menu_items
            .iter()
            .filter(|item| item.menu == menu)
            // 実行できない外部拡張コマンドの項目は描画しない。
            .filter(|item| match item.command.as_ref() {
                Some(command) => find_command(command.as_str()).is_some(),
                None => self
                    .menu_item_owners
                    .get(&format!("{}/{}", item.menu, item.id))
                    .is_some_and(|owner| owner == CORE_OWNER),
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|item| item.order);
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use types::extension_ui::{ChromeItemDeclaration, ChromeItemVisibility, CommandDeclaration};

    fn extension(owner: &str) -> StaticChrome {
        StaticChrome {
            schema: 1,
            commands: vec![CommandDeclaration::new(
                format!("{owner}.save"),
                "menu.file.save",
                "save",
                500,
            )],
            items: vec![ChromeItemDeclaration {
                id: format!("{owner}.save"),
                source: types::extension_ui::ChromeSlotSource::Command(
                    format!("{owner}.save").into(),
                ),
                surface: ChromeSurface::TopBar,
                region: ChromeRegion::End,
                order: 500,
                visibility: ChromeItemVisibility::Always,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn builtin_declarations_are_available_without_extension_state() {
        let registry = ChromeRegistry::new();
        assert!(
            registry
                .command(crate::ids::COMMAND_SAVE_DOCUMENT)
                .is_some()
        );
        assert!(
            !registry
                .items(ChromeSurface::TopBar, ChromeRegion::End, &[])
                .is_empty()
        );
        assert!(!registry.menu_items("file").is_empty());
    }

    #[test]
    fn replacing_extensions_removes_stopped_items() {
        let one = extension("dev.example.one");
        let mut registry = ChromeRegistry::new();
        registry
            .replace_extensions([("dev.example.one", &one)])
            .unwrap();
        assert!(registry.command("dev.example.one.save").is_some());

        registry.replace_extensions([]).unwrap();
        assert!(registry.command("dev.example.one.save").is_none());
        assert!(
            registry
                .command(crate::ids::COMMAND_SAVE_DOCUMENT)
                .is_some()
        );
    }

    #[test]
    fn conflicting_or_foreign_declarations_are_rejected_without_mutation() {
        let mut registry = ChromeRegistry::new();
        let before = registry.commands().count();
        let mut conflict = extension("dev.example.one");
        conflict.commands[0].id = crate::ids::COMMAND_SAVE_DOCUMENT.into();
        assert!(
            registry
                .replace_extensions([("dev.example.one", &conflict)])
                .is_err()
        );
        assert_eq!(registry.commands().count(), before);
        assert!(registry.command("dev.example.one.save").is_none());
    }
}
