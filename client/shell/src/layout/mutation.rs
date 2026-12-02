use super::*;

impl DockLayout {
    pub fn set_zone_open(&mut self, position: ZonePosition, open: bool) {
        self.zones
            .get_mut(&position)
            .expect("全Zoneを保持する")
            .set_open(open);
    }

    pub fn set_panel_open(&mut self, id: &PanelId, open: bool) -> bool {
        self.zone_for_panel(id).is_some_and(|position| {
            self.zones
                .get_mut(&position)
                .unwrap()
                .set_panel_open(id, open)
        })
    }

    pub fn insert_tab_in_panel(&mut self, id: &PanelId, tab: PanelTab, keep_active: bool) -> bool {
        if self
            .placements()
            .iter()
            .any(|(existing, _)| existing.instance_id() == tab.instance_id())
        {
            return false;
        }
        let Some(panel) = self.panel_mut(id) else {
            return false;
        };
        let active = panel.active.clone();
        panel.activate_without_open(tab);
        if keep_active && active.is_some() {
            panel.active = active;
        }
        true
    }

    pub fn activate_existing_tab(&mut self, tab: &PanelTab) -> bool {
        let Some(id) = self.panel_for_tab(tab) else {
            return false;
        };
        self.panel_mut(&id).unwrap().active = Some(tab.clone());
        true
    }

    pub(super) fn allocate_id(&mut self) -> PanelId {
        loop {
            let id = PanelId::new(self.next_id);
            self.next_id = self.next_id.wrapping_add(1);
            if self.panel(&id).is_none() {
                return id;
            }
        }
    }

    /// 空Zoneへの初回追加はPanelを生成する。空のPanelを追加先として残さない。
    pub fn open_tab(&mut self, position: ZonePosition, tab: PanelTab) -> Result<PanelId, ()> {
        if let Some(id) = self.find_tab(&tab) {
            self.panel_mut(&id).unwrap().activate(tab);
            let position = self.zone_for_panel(&id).expect("既存PanelはZoneに所属する");
            let zone = self.zones.get_mut(&position).unwrap();
            zone.cancel_empty_close(&id);
            zone.set_open(true);
            return Ok(id);
        }
        if self
            .zones
            .values()
            .flat_map(|zone| zone.panels.values())
            .flat_map(|panel| &panel.tabs)
            .any(|existing| existing.instance_id() == tab.instance_id())
        {
            return Err(());
        }
        if let Some(id) = self.zone(position).panels.keys().next().cloned() {
            self.panel_mut(&id).unwrap().activate(tab);
            let zone = self.zones.get_mut(&position).unwrap();
            zone.cancel_empty_close(&id);
            zone.set_open(true);
            return Ok(id);
        }
        let id = self.allocate_id();
        assert!(
            self.zones
                .get_mut(&position)
                .unwrap()
                .add_panel(id.clone(), vec![tab], None)
        );
        Ok(id)
    }

    pub fn tab_is_pinned(&self, tab: &PanelTab) -> bool {
        self.find_tab(tab)
            .and_then(|id| self.panel(&id))
            .is_some_and(|panel| panel.pinned.contains(tab))
    }

    pub fn set_tab_pinned(&mut self, tab: &PanelTab, pinned: bool) -> bool {
        self.find_tab(tab)
            .and_then(|id| self.panel_mut(&id))
            .is_some_and(|panel| panel.set_pinned(tab, pinned))
    }

    pub fn reorder_tabs(
        &mut self,
        panel: &PanelId,
        tab: &PanelTab,
        target: &PanelTab,
        after: bool,
    ) -> bool {
        self.panel_mut(panel)
            .is_some_and(|panel| panel.reorder(tab, target, after))
    }

    pub fn move_tab_to_zone(
        &mut self,
        position: ZonePosition,
        tab: PanelTab,
        now: Instant,
    ) -> Result<PanelId, ()> {
        let Some(source) = self.find_tab(&tab) else {
            return self.open_tab(position, tab);
        };
        if self.zone_for_panel(&source) == Some(position) {
            self.panel_mut(&source).unwrap().activate(tab);
            self.set_panel_open(&source, true);
            return Ok(source);
        }
        let target = self
            .first_panel_in_zone(position)
            .or_else(|| self.zone(position).panels.keys().next().cloned());
        if let Some(target) = target {
            let mut candidate = self.clone();
            candidate.set_panel_open(&target, true);
            let result =
                candidate.drop_tab(&source, &tab, &PanelDrop::Into(target), (0.0, 0.0), now)?;
            *self = candidate;
            return Ok(result);
        }
        let mut candidate = self.clone();
        let pinned = candidate.tab_is_pinned(&tab);
        let source_position = candidate.zone_for_panel(&source).ok_or(())?;
        let id = candidate.allocate_id();
        if !candidate.zones.get_mut(&position).unwrap().add_panel(
            id.clone(),
            vec![tab.clone()],
            None,
        ) {
            return Err(());
        }
        candidate.panel_mut(&source).unwrap().remove(&tab);
        if pinned {
            candidate.panel_mut(&id).unwrap().set_pinned(&tab, true);
        }
        if candidate.panel(&source).unwrap().tabs.is_empty() {
            candidate
                .zones
                .get_mut(&source_position)
                .unwrap()
                .begin_empty_close(&source, now);
        }
        if !candidate.valid() {
            return Err(());
        }
        *self = candidate;
        Ok(id)
    }

    pub fn finish_empty_close(&mut self, id: &PanelId) -> bool {
        self.zone_for_panel(id).is_some_and(|position| {
            self.zones
                .get_mut(&position)
                .unwrap()
                .finish_empty_close(id)
        })
    }

    /// 既存Panel内のTabを、同じ位置・選択・ピン留めを保ったまま別の参照へ置き換える。
    ///
    /// 個体IDが同じなら参照だけを差し替えられる。Terminal タブの起動後に
    /// Resource を結び直す用途。個体IDが変わるときは重複を拒否する。
    pub fn rebind_tab(&mut self, old: &PanelTab, new: PanelTab) -> bool {
        let Some(panel_id) = self.find_tab(old) else {
            return false;
        };
        if old.instance_id() != new.instance_id()
            && self
                .placements()
                .iter()
                .any(|(existing, _)| existing.instance_id() == new.instance_id())
        {
            return false;
        }
        let Some(panel) = self.panel_mut(&panel_id) else {
            return false;
        };
        let Some(index) = panel.tabs.iter().position(|tab| tab == old) else {
            return false;
        };
        let pinned = panel.pinned.remove(old);
        panel.tabs[index] = new.clone();
        if pinned {
            panel.pinned.insert(new.clone());
        }
        if panel.active.as_ref() == Some(old) {
            panel.active = Some(new);
        }
        true
    }

    pub fn remove_tab(&mut self, id: &PanelId, tab: &PanelTab, now: Instant) -> bool {
        let Some(position) = self.zone_for_panel(id) else {
            return false;
        };
        if !self.panel_mut(id).is_some_and(|panel| panel.remove(tab)) {
            return false;
        }
        if self.panel(id).is_some_and(|panel| panel.tabs.is_empty()) {
            self.zones
                .get_mut(&position)
                .unwrap()
                .begin_empty_close(id, now);
        }
        true
    }

    pub fn finish_due_closes(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for zone in self.zones.values_mut() {
            for id in zone.closing_ids() {
                if zone.closing_since(&id).is_some_and(|started| {
                    now.saturating_duration_since(started)
                        >= crate::panel_transition::PANEL_ANIMATION_DURATION
                }) {
                    changed |= zone.finish_empty_close(&id);
                }
            }
            zone.finish_animations(now);
        }
        changed
    }
}
