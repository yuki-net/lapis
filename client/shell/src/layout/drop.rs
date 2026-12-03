use super::*;

impl DockLayout {
    /// Previewも確定も同じ候補生成を使用し、Preview時は現在の状態に触れない。
    pub fn preview_drop(
        &self,
        source: &PanelId,
        tab: &PanelTab,
        target: &PanelDrop,
        target_zone_size: (f32, f32),
        now: Instant,
    ) -> Result<(Self, PanelId), ()> {
        let mut preview = self.clone();
        let id = preview.drop_tab(source, tab, target, target_zone_size, now)?;
        Ok((preview, id))
    }

    /// Drop候補は全操作を複製上で検査してから確定する。Resourceは変更しない。
    pub fn drop_tab(
        &mut self,
        source: &PanelId,
        tab: &PanelTab,
        target: &PanelDrop,
        target_zone_size: (f32, f32),
        now: Instant,
    ) -> Result<PanelId, ()> {
        let mut candidate = self.clone();
        if let PanelDrop::IntoZone(position) = target {
            if !candidate.zone_open(*position)
                || candidate.zone_has_panels(*position)
                || !candidate
                    .panel(source)
                    .is_some_and(|panel| panel.contains(tab))
            {
                return Err(());
            }
            let id = candidate.move_tab_to_zone(*position, tab.clone(), now)?;
            *self = candidate;
            return Ok(id);
        }
        let pinned = candidate.tab_is_pinned(tab);
        let source_position = candidate.zone_for_panel(source).ok_or(())?;
        if !candidate
            .panel(source)
            .is_some_and(|panel| panel.contains(tab))
        {
            return Err(());
        }
        let target_id = match target {
            PanelDrop::Into(id) => id,
            PanelDrop::Edge { panel, .. } => panel,
            PanelDrop::IntoZone(_) => unreachable!(),
        };
        let target_position = candidate.zone_for_panel(target_id).ok_or(())?;
        if !candidate.zone(target_position).open
            || !candidate.panel(target_id).is_some_and(|panel| panel.open)
            || candidate
                .zone(target_position)
                .closing_since(target_id)
                .is_some()
        {
            return Err(());
        }
        if matches!(target, PanelDrop::Into(id) if id == source) {
            candidate
                .panel_mut(source)
                .unwrap()
                .activate_without_open(tab.clone());
            *self = candidate;
            return Ok(source.clone());
        }
        let destination = match target {
            PanelDrop::Into(id) => id.clone(),
            PanelDrop::Edge { panel, edge } => {
                if !candidate.can_add_panel(target_position)
                    || candidate.growth_panel(target_position).as_ref() != Some(panel)
                    || !crate::panel_layout::insertion_edges(target_position).contains(edge)
                {
                    return Err(());
                }
                let (axis, before) = match edge {
                    PanelEdge::Left => (Axis::Horizontal, true),
                    PanelEdge::Right => (Axis::Horizontal, false),
                    PanelEdge::Top => (Axis::Vertical, true),
                };
                let id = candidate.allocate_id();
                if !candidate
                    .zones
                    .get_mut(&target_position)
                    .unwrap()
                    .add_panel(id.clone(), vec![tab.clone()], Some((panel, axis, before)))
                {
                    return Err(());
                }
                id
            }
            PanelDrop::IntoZone(_) => unreachable!(),
        };
        candidate.panel_mut(source).unwrap().remove(tab);
        if matches!(target, PanelDrop::Into(_)) {
            candidate
                .panel_mut(&destination)
                .unwrap()
                .activate_without_open(tab.clone());
            candidate
                .zones
                .get_mut(&target_position)
                .unwrap()
                .cancel_empty_close(&destination);
        }
        if pinned {
            candidate
                .panel_mut(&destination)
                .unwrap()
                .set_pinned(tab, true);
        }
        if candidate.panel(source).unwrap().tabs.is_empty() {
            candidate
                .zones
                .get_mut(&source_position)
                .unwrap()
                .begin_empty_close(source, now);
        }
        if matches!(target, PanelDrop::Edge { .. }) {
            let sizes = candidate
                .zone(target_position)
                .allocations(
                    target_zone_size,
                    f32::from(client_ui_kit::tokens::spacing::GAP),
                )
                .ok_or(())?;
            let minimum = crate::zone_policy::PanelConstraints::COMMON.interactive_min_extent;
            if !sizes.contains_key(&destination)
                || sizes
                    .values()
                    .any(|(width, height)| *width < minimum || *height < minimum)
            {
                return Err(());
            }
        }
        if !candidate.valid() {
            return Err(());
        }
        *self = candidate;
        Ok(destination)
    }
}
