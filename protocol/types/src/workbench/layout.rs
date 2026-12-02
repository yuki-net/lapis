use serde::{Deserialize, Serialize};

use super::tab::TabRef;

pub const ZONE_LAYOUT_VERSION: u16 = 3;

/// Viewの配置だけを保存し、DocumentやTerminalの所有権は含めない。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneLayoutViewState {
    pub version: u16,
    pub zones: Vec<ZoneViewState>,
    pub bottom_span_left: bool,
    pub bottom_span_right: bool,
}

impl ZoneLayoutViewState {
    /// アクティブタブはClientごとに独立するため、共有状態から外す。
    pub(super) fn clear_active_tabs(&mut self) {
        for zone in &mut self.zones {
            for panel in &mut zone.panels {
                panel.active_tab = None;
            }
        }
    }

    /// 共有状態に含まれないアクティブタブを、現在のClientの選択で補う。
    /// 同じPanelに残っているタブだけを対象にし、別Clientの構成変更を打ち消さない。
    pub fn retain_active_tabs_from(&mut self, local: &Self) {
        for zone in &mut self.zones {
            let Some(local_zone) = local
                .zones
                .iter()
                .find(|candidate| candidate.position == zone.position)
            else {
                continue;
            };
            for panel in &mut zone.panels {
                if panel.active_tab.is_some() {
                    continue;
                }
                let Some(local_panel) = local_zone
                    .panels
                    .iter()
                    .find(|candidate| candidate.id == panel.id)
                else {
                    continue;
                };
                let Some(active) = &local_panel.active_tab else {
                    continue;
                };
                if let Some(tab) = panel.tabs.iter().find(|tab| tab.same_identity(active)) {
                    panel.active_tab = Some(tab.clone());
                }
            }
        }
    }

    /// 旧 Client が省略した View ID を、同じ Layout の一意な個体から引き継ぐ。
    pub fn preserve_view_ids_from(&mut self, previous: &Self) {
        use std::collections::btree_map::Entry;
        let mut ids = std::collections::BTreeMap::<&str, Option<&str>>::new();
        for tab in previous
            .zones
            .iter()
            .flat_map(|zone| &zone.panels)
            .flat_map(|panel| &panel.tabs)
        {
            if let TabRef::View { id, view } = tab {
                match ids.entry(id) {
                    Entry::Vacant(entry) => {
                        entry.insert(view.as_deref());
                    }
                    Entry::Occupied(mut entry) => {
                        entry.insert(None);
                    }
                }
            }
        }
        let restore = |tab: &mut TabRef| {
            if let TabRef::View { id, view } = tab
                && view.is_none()
                && let Some(Some(previous)) = ids.get(id.as_str())
            {
                *view = Some((*previous).to_owned());
            }
        };
        for panel in self.zones.iter_mut().flat_map(|zone| &mut zone.panels) {
            for tab in &mut panel.tabs {
                restore(tab);
            }
            for tab in &mut panel.pinned_tabs {
                restore(tab);
            }
            if let Some(tab) = &mut panel.active_tab {
                restore(tab);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoneViewState {
    pub position: String,
    pub open: bool,
    pub extent_ratio: f32,
    pub layout: Option<PanelLayoutViewState>,
    pub panels: Vec<ZonePanelViewState>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PanelLayoutViewState {
    Panel {
        id: String,
    },
    Arrangement {
        direction: String,
        children: Vec<PanelLayoutViewState>,
        weights: Vec<f32>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZonePanelViewState {
    pub id: String,
    #[serde(default)]
    pub tabs: Vec<TabRef>,
    /// ピン留めされたタブ。古い保存データには存在しないため default で補う。
    #[serde(default)]
    pub pinned_tabs: Vec<TabRef>,
    #[serde(default)]
    pub active_tab: Option<TabRef>,
    pub open: bool,
}
