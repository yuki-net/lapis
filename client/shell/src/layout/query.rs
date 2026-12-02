use super::*;

impl DockLayout {
    pub fn first_panel_in_zone(&self, position: ZonePosition) -> Option<PanelId> {
        let mut ids = Vec::new();
        self.zone(position).layout.as_ref()?.panels(&mut ids);
        ids.into_iter()
            .find(|id| self.panel(id).is_some_and(|panel| panel.open))
    }

    pub fn zone_open(&self, position: ZonePosition) -> bool {
        self.zone(position).open
    }

    pub fn zone_has_panels(&self, position: ZonePosition) -> bool {
        !self.zone(position).panels.is_empty()
    }

    pub fn can_add_panel(&self, position: ZonePosition) -> bool {
        crate::zone_policy::ZonePolicy::for_position(position)
            .can_add(self.zone(position).panels.len())
    }

    pub fn growth_panel(&self, position: ZonePosition) -> Option<PanelId> {
        let policy = crate::zone_policy::ZonePolicy::for_position(position);
        let (_, before) = policy.growth()?;
        let mut ids = Vec::new();
        self.zone(position).layout.as_ref()?.panels(&mut ids);
        if before {
            ids.first().cloned()
        } else {
            ids.last().cloned()
        }
    }

    /// ZoneへPanelを追加できる端。Mainには追加端が無い。
    pub(crate) fn split_edge(&self, position: ZonePosition) -> Option<PanelEdge> {
        crate::panel_layout::insertion_edges(position)
            .first()
            .copied()
    }

    /// Tabを分割で別Panelへ移せるか。
    ///
    /// 追加できるのはZoneの成長端だけなので、成長端のPanelにあるTabだけを許可する。
    /// 移動元にTabが残らない場合も空Panelになるため拒否する。
    pub(crate) fn can_split_tab(&self, panel: &PanelId, tab: &PanelTab) -> bool {
        let Some(position) = self.zone_for_panel(panel) else {
            return false;
        };
        let Some(target) = self.growth_panel(position) else {
            return false;
        };
        self.can_add_panel(position)
            && self.zone_open(position)
            && self.split_edge(position).is_some()
            && panel == &target
            && self.panel(&target).is_some_and(|target| target.open)
            && self.zone(position).closing_since(&target).is_none()
            && self.panel(panel).is_some_and(|source| {
                source.open && source.contains(tab) && source.tabs.iter().any(|other| other != tab)
            })
    }

    pub fn panel_for_tab(&self, tab: &PanelTab) -> Option<PanelId> {
        self.find_tab(tab)
    }

    pub fn panel_ids(&self) -> Vec<PanelId> {
        let mut ids = Vec::new();
        for position in POSITIONS {
            if let Some(layout) = &self.zone(position).layout {
                layout.panels(&mut ids);
            }
        }
        ids
    }

    pub fn panels(&self) -> Vec<&PanelHost> {
        self.panel_ids()
            .iter()
            .filter_map(|id| self.panel(id))
            .collect()
    }

    pub fn visible_panels(&self) -> impl Iterator<Item = &PanelHost> {
        self.zones
            .values()
            .filter(|zone| zone.open)
            .flat_map(|zone| zone.panels.values())
            .filter(|panel| panel.open)
    }

    pub fn placements(&self) -> Vec<(PanelTab, PanelId)> {
        self.zones
            .values()
            .flat_map(|zone| zone.panels.iter())
            .flat_map(|(id, panel)| panel.tabs.iter().cloned().map(move |tab| (tab, id.clone())))
            .collect()
    }
    pub(crate) fn zone(&self, position: ZonePosition) -> &Zone {
        self.zones.get(&position).expect("全Zoneを保持する")
    }

    pub fn panel(&self, id: &PanelId) -> Option<&PanelHost> {
        self.zones.values().find_map(|zone| zone.panels.get(id))
    }

    pub(super) fn panel_mut(&mut self, id: &PanelId) -> Option<&mut PanelHost> {
        self.zones
            .values_mut()
            .find_map(|zone| zone.panels.get_mut(id))
    }

    pub fn zone_for_panel(&self, id: &PanelId) -> Option<ZonePosition> {
        self.zones
            .iter()
            .find_map(|(position, zone)| zone.panels.contains_key(id).then_some(*position))
    }

    pub fn find_tab(&self, tab: &PanelTab) -> Option<PanelId> {
        self.zones
            .values()
            .flat_map(|zone| &zone.panels)
            .find_map(|(id, panel)| panel.contains(tab).then_some(id.clone()))
    }

    pub fn has_closing_panels(&self) -> bool {
        self.zones
            .values()
            .any(|zone| zone.animating(Instant::now()))
    }

    pub fn valid(&self) -> bool {
        let mut ids = HashSet::new();
        let mut instances = HashSet::new();
        POSITIONS.iter().all(|position| {
            self.zones.get(position).is_some_and(|zone| {
                zone.position == *position
                    && zone.valid()
                    && zone.panels.iter().all(|(id, panel)| {
                        ids.insert(id.clone())
                            && panel.tabs.iter().all(|tab| {
                                !tab.instance_id().as_str().is_empty()
                                    && instances.insert(tab.instance_id())
                            })
                    })
            })
        }) && self.zones.len() == POSITIONS.len()
    }
}
