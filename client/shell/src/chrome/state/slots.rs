//! バー項目の配置解決と並び順。

use protocol_types::extension_ui::{
    ChromeItemVisibility, ChromeRegion, ChromeSlotPlacement, ChromeSlotSource, ChromeSurface,
    CustomShortcut, SidebarColumns, TabDisplay,
};

use super::ChromeState;

/// 並び順の間隔。ドロップ位置の前後へ挿入する余白として使う。
const SLOT_ORDER_STEP: i32 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChromeSlot {
    pub id: String,
    pub source: ChromeSlotSource,
    pub surface: ChromeSurface,
    pub region: ChromeRegion,
    pub order: i32,
    pub hidden: bool,
    pub visibility: ChromeItemVisibility,
}

impl ChromeSlot {
    fn placement(&self) -> ChromeSlotPlacement {
        ChromeSlotPlacement {
            id: self.id.clone(),
            surface: self.surface,
            region: self.region,
            order: self.order,
            hidden: self.hidden,
        }
    }
}

impl ChromeState {
    pub fn tab_display(&self) -> TabDisplay {
        self.layout.tab_display
    }

    pub fn set_tab_display(&mut self, display: TabDisplay) {
        self.layout.tab_display = display;
    }

    /// 4 表示モードを 既定→テキスト→アイコン→両方 の順に切り替える。
    pub fn cycle_tab_display(&mut self) -> TabDisplay {
        let next = match self.layout.tab_display {
            TabDisplay::Default => TabDisplay::Text,
            TabDisplay::Text => TabDisplay::Icon,
            TabDisplay::Icon => TabDisplay::Both,
            TabDisplay::Both => TabDisplay::Default,
        };
        self.layout.tab_display = next;
        next
    }

    pub fn sidebar_columns(&self) -> SidebarColumns {
        self.layout.sidebar_columns
    }

    pub fn set_sidebar_columns(&mut self, columns: SidebarColumns) {
        self.layout.sidebar_columns = columns;
    }

    pub fn toggle_sidebar_columns(&mut self) -> SidebarColumns {
        let next = match self.layout.sidebar_columns {
            SidebarColumns::One => SidebarColumns::Two,
            SidebarColumns::Two => SidebarColumns::One,
        };
        self.layout.sidebar_columns = next;
        next
    }

    /// 宣言の推奨位置を利用者配置へ実体化する。編集開始時に一度だけ呼ぶ。
    fn ensure_materialized(&mut self) {
        if self.layout.slots.is_empty() {
            let slots = self.materialized_slots();
            self.layout.slots = slots.iter().map(ChromeSlot::placement).collect();
        }
    }

    /// 宣言 + 利用者配置 + カスタムショートカットを 1 本の一覧へ解決する。
    fn materialized_slots(&self) -> Vec<ChromeSlot> {
        let mut slots = super::super::declaration::CHROME_ITEMS
            .iter()
            .map(|item| ChromeSlot {
                id: item.id.into(),
                source: item.source.declared(),
                surface: item.surface,
                region: item.region,
                order: item.order,
                hidden: false,
                visibility: item.visibility,
            })
            .collect::<Vec<_>>();
        for placement in &self.layout.slots {
            if let Some(slot) = slots.iter_mut().find(|slot| slot.id == placement.id) {
                slot.surface = placement.surface;
                slot.region = placement.region;
                slot.order = placement.order;
                slot.hidden = placement.hidden;
            } else if let Some(shortcut) = self.layout.custom_shortcut(&placement.id) {
                slots.push(Self::custom_slot(shortcut, placement));
            }
        }
        // Stage 1A の top_items だけを持つ保存値を、上バーの並びへ引き継ぐ。
        if self.layout.slots.is_empty() && !self.layout.legacy_top_items.is_empty() {
            let listed = self
                .layout
                .legacy_top_items
                .iter()
                .filter_map(|command| {
                    slots
                        .iter()
                        .find(|slot| {
                            slot.surface == ChromeSurface::TopBar
                                && slot.source == ChromeSlotSource::Command(command.clone())
                        })
                        .map(|slot| slot.id.clone())
                })
                .collect::<Vec<_>>();
            let mut next = listed.len() as i32 * SLOT_ORDER_STEP;
            for slot in slots
                .iter_mut()
                .filter(|slot| slot.surface == ChromeSurface::TopBar)
            {
                if let Some(index) = listed.iter().position(|id| id == &slot.id) {
                    slot.order = (index as i32 + 1) * SLOT_ORDER_STEP;
                } else {
                    next += SLOT_ORDER_STEP;
                    slot.order = next;
                }
            }
        }
        // 配置がまだ無いカスタムショートカットはパレットに出す。
        for shortcut in &self.layout.custom_shortcuts {
            if !slots.iter().any(|slot| slot.id == shortcut.id) {
                slots.push(Self::custom_slot(
                    shortcut,
                    &ChromeSlotPlacement {
                        id: shortcut.id.clone(),
                        surface: ChromeSurface::TopBar,
                        region: ChromeRegion::End,
                        order: SLOT_ORDER_STEP,
                        hidden: true,
                    },
                ));
            }
        }
        slots
    }

    fn custom_slot(shortcut: &CustomShortcut, placement: &ChromeSlotPlacement) -> ChromeSlot {
        ChromeSlot {
            id: shortcut.id.clone(),
            source: ChromeSlotSource::Custom(shortcut.id.clone()),
            surface: placement.surface,
            region: placement.region,
            order: placement.order,
            hidden: placement.hidden,
            visibility: ChromeItemVisibility::Always,
        }
    }

    /// 面・領域へ配置済みの項目。並びは利用者順。
    pub fn slots(&self, surface: ChromeSurface, region: ChromeRegion) -> Vec<ChromeSlot> {
        let mut slots = self
            .materialized_slots()
            .into_iter()
            .filter(|slot| !slot.hidden && slot.surface == surface && slot.region == region)
            .collect::<Vec<_>>();
        slots.sort_by_key(|slot| (slot.order, slot.id.clone()));
        slots
    }

    /// カスタマイズ画面に出す未配置項目。
    pub fn hidden_slots(&self) -> Vec<ChromeSlot> {
        let mut slots = self
            .materialized_slots()
            .into_iter()
            .filter(|slot| slot.hidden)
            .collect::<Vec<_>>();
        slots.sort_by_key(|slot| (slot.surface, slot.region, slot.order, slot.id.clone()));
        slots
    }

    /// 面へ配置済みの項目（非表示を含む）。カスタマイズ画面の一覧に使う。
    pub fn placed_slots(&self, surface: ChromeSurface) -> Vec<ChromeSlot> {
        let mut slots = self
            .materialized_slots()
            .into_iter()
            .filter(|slot| slot.surface == surface && !slot.hidden)
            .collect::<Vec<_>>();
        slots.sort_by_key(|slot| (slot.region, slot.order, slot.id.clone()));
        slots
    }

    pub fn all_slots(&self) -> Vec<ChromeSlot> {
        let mut slots = self.materialized_slots();
        slots.sort_by_key(|slot| {
            (
                slot.surface,
                slot.region,
                slot.order,
                slot.hidden,
                slot.id.clone(),
            )
        });
        slots
    }

    /// 項目を別の面・領域へ移す。`before` が指す項目の直前へ入れる。
    pub fn move_slot(
        &mut self,
        id: &str,
        surface: ChromeSurface,
        region: ChromeRegion,
        before: Option<&str>,
    ) -> bool {
        self.ensure_materialized();
        let Some(index) = self
            .layout
            .slots
            .iter()
            .position(|placement| placement.id == id)
        else {
            return false;
        };
        {
            let placement = &mut self.layout.slots[index];
            placement.surface = surface;
            placement.region = region;
            placement.hidden = false;
        }
        self.reorder_region(surface, region, Some(id), before);
        true
    }

    /// 面・領域内の並びを詰め直す。`moved` は末尾へ置いたあと `before` の直前へ差し込む。
    fn reorder_region(
        &mut self,
        surface: ChromeSurface,
        region: ChromeRegion,
        moved: Option<&str>,
        before: Option<&str>,
    ) {
        let mut ids = self
            .layout
            .slots
            .iter()
            .filter(|placement| {
                placement.surface == surface
                    && placement.region == region
                    && Some(placement.id.as_str()) != moved
            })
            .collect::<Vec<_>>();
        ids.sort_by_key(|placement| (placement.order, placement.id.clone()));
        let mut ordered = ids
            .iter()
            .map(|placement| placement.id.clone())
            .collect::<Vec<_>>();
        if let Some(moved) = moved {
            let insert_at = before
                .and_then(|before| ordered.iter().position(|id| id == before))
                .unwrap_or(ordered.len());
            ordered.insert(insert_at, moved.to_owned());
        }
        for (index, id) in ordered.into_iter().enumerate() {
            if let Some(placement) = self
                .layout
                .slots
                .iter_mut()
                .find(|placement| placement.id == id)
            {
                placement.order = (index as i32 + 1) * SLOT_ORDER_STEP;
            }
        }
    }

    /// ON/OFF。非表示はパレットに残り、位置は保持する。
    pub fn set_slot_hidden(&mut self, id: &str, hidden: bool) -> bool {
        self.ensure_materialized();
        let Some(placement) = self
            .layout
            .slots
            .iter_mut()
            .find(|placement| placement.id == id)
        else {
            return false;
        };
        placement.hidden = hidden;
        true
    }

    /// 未配置項目を推奨領域の末尾へ戻す。
    pub fn show_slot_at_default(&mut self, id: &str) -> bool {
        self.ensure_materialized();
        let Some(declaration) = super::super::declaration::CHROME_ITEMS
            .iter()
            .find(|item| item.id == id)
        else {
            return self.set_slot_hidden(id, false);
        };
        let surface = declaration.surface;
        let region = declaration.region;
        self.move_slot(id, surface, region, None)
    }

    pub fn reset_slots(&mut self) {
        self.layout.slots.clear();
    }

    /// 登録済みコマンドへ結び付けたショートカットを作り、指定面の末尾へ置く。
    pub fn add_custom_shortcut(
        &mut self,
        label: protocol_types::extension_ui::MessageId,
        resolved_label: Option<String>,
        command: protocol_types::extension_ui::CommandId,
        icon: protocol_types::extension_ui::IconId,
        surface: ChromeSurface,
    ) -> Option<String> {
        self.ensure_materialized();
        let mut serial = 1;
        let id = loop {
            let candidate = format!("chrome.custom.{serial}");
            if !self
                .layout
                .custom_shortcuts
                .iter()
                .any(|shortcut| shortcut.id == candidate)
            {
                break candidate;
            }
            serial += 1;
        };
        let shortcut = CustomShortcut {
            id: id.clone(),
            label,
            resolved_label,
            command,
            icon,
        };
        shortcut.validate().ok()?;
        self.layout.custom_shortcuts.push(shortcut);
        self.layout.slots.push(ChromeSlotPlacement {
            id: id.clone(),
            surface,
            region: ChromeRegion::End,
            order: SLOT_ORDER_STEP,
            hidden: false,
        });
        self.reorder_region(surface, ChromeRegion::End, Some(&id), None);
        Some(id)
    }

    pub fn custom_shortcuts(&self) -> &[CustomShortcut] {
        &self.layout.custom_shortcuts
    }

    /// カスタムショートカットとその配置を削除する。組み込み項目は削除しない。
    pub fn remove_custom_shortcut(&mut self, id: &str) -> bool {
        let before = self.layout.custom_shortcuts.len();
        self.layout
            .custom_shortcuts
            .retain(|shortcut| shortcut.id != id);
        if self.layout.custom_shortcuts.len() == before {
            return false;
        }
        self.layout.slots.retain(|placement| placement.id != id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_slots_use_declared_surfaces_and_widgets() {
        let chrome = ChromeState::default();
        let top = chrome.slots(ChromeSurface::TopBar, ChromeRegion::Start);
        assert!(top.iter().any(|slot| slot.id == "chrome.header-menu"));
        let bottom = chrome.slots(ChromeSurface::BottomBar, ChromeRegion::Start);
        assert!(bottom.iter().any(|slot| slot.id == "chrome.breadcrumb"));
        assert!(top.iter().all(|slot| slot.source.kind()
            == protocol_types::extension_ui::ChromeSlotSourceKind::Command));
        assert!(chrome.hidden_slots().is_empty());
    }

    #[test]
    fn moving_and_hiding_slots_materializes_a_stable_order() {
        let mut chrome = ChromeState::default();
        assert!(chrome.move_slot(
            "chrome.open-search",
            ChromeSurface::BottomBar,
            ChromeRegion::End,
            Some("chrome.line-ending"),
        ));
        let end = chrome.slots(ChromeSurface::BottomBar, ChromeRegion::End);
        let search = end
            .iter()
            .position(|slot| slot.id == "chrome.open-search")
            .unwrap();
        let line = end
            .iter()
            .position(|slot| slot.id == "chrome.line-ending")
            .unwrap();
        assert!(search + 1 == line, "{end:?}");
        assert!(chrome.set_slot_hidden("chrome.status", true));
        assert!(
            chrome
                .hidden_slots()
                .iter()
                .any(|slot| slot.id == "chrome.status")
        );
        assert!(
            chrome
                .slots(ChromeSurface::BottomBar, ChromeRegion::Center)
                .is_empty()
        );
        assert!(chrome.show_slot_at_default("chrome.status"));
        assert!(
            chrome
                .slots(ChromeSurface::BottomBar, ChromeRegion::Center)
                .iter()
                .any(|slot| slot.id == "chrome.status")
        );
    }

    #[test]
    fn custom_shortcuts_are_placed_on_the_selected_surface() {
        let mut chrome = ChromeState::default();
        let id = chrome
            .add_custom_shortcut(
                "command.save-document".into(),
                None,
                "snowfairy.command.save-document".into(),
                "save".into(),
                ChromeSurface::TopBar,
            )
            .unwrap();
        let top = chrome.slots(ChromeSurface::TopBar, ChromeRegion::End);
        assert!(top.iter().any(|slot| slot.id == id));
        assert_eq!(chrome.custom_shortcuts().len(), 1);
        assert!(chrome.remove_custom_shortcut(&id));
        assert!(chrome.custom_shortcuts().is_empty());
        assert!(
            chrome
                .slots(ChromeSurface::TopBar, ChromeRegion::End)
                .iter()
                .all(|slot| slot.id != id)
        );
        assert!(!chrome.remove_custom_shortcut(&id));
    }

    #[test]
    fn legacy_top_items_order_is_migrated_on_restore() {
        let layout = protocol_types::extension_ui::ChromeLayout {
            legacy_top_items: vec![
                "snowfairy.command.open-notifications".into(),
                "snowfairy.command.open-quick-search".into(),
            ],
            ..Default::default()
        };
        let mut chrome = ChromeState::default();
        chrome.restore_layout(layout);
        let end = chrome.slots(ChromeSurface::TopBar, ChromeRegion::End);
        assert_eq!(
            end.iter().map(|slot| slot.id.as_str()).collect::<Vec<_>>(),
            [
                "chrome.open-notifications",
                "chrome.open-search",
                "chrome.open-settings-menu"
            ]
        );
    }

    #[test]
    fn tab_display_cycles_and_sidebar_columns_toggle() {
        let mut chrome = ChromeState::default();
        assert_eq!(chrome.tab_display(), TabDisplay::Default);
        assert_eq!(chrome.cycle_tab_display(), TabDisplay::Text);
        assert_eq!(chrome.cycle_tab_display(), TabDisplay::Icon);
        assert_eq!(chrome.cycle_tab_display(), TabDisplay::Both);
        assert_eq!(chrome.cycle_tab_display(), TabDisplay::Default);
        assert_eq!(chrome.sidebar_columns(), SidebarColumns::One);
        assert_eq!(chrome.toggle_sidebar_columns(), SidebarColumns::Two);
        assert_eq!(chrome.toggle_sidebar_columns(), SidebarColumns::One);
    }
}
