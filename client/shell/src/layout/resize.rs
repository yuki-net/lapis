use super::*;

impl DockLayout {
    /// 明示的な境界操作だけがZoneのサイズや開閉状態を変更する。
    pub fn resize_zone(
        &mut self,
        position: ZonePosition,
        value: f32,
        maximum: f32,
        shrinking: bool,
    ) -> bool {
        let policy = crate::zone_policy::ZonePolicy::for_position(position);
        if !policy.user_closable || !value.is_finite() || !maximum.is_finite() {
            return false;
        }
        if value < policy.close_threshold && shrinking {
            self.set_zone_open(position, false);
            true
        } else if value >= policy.close_threshold && maximum >= policy.interactive_min_extent {
            let other = match position {
                ZonePosition::Left => self.zone(ZonePosition::Right),
                ZonePosition::Right => self.zone(ZonePosition::Left),
                _ => self.zone(ZonePosition::Main),
            };
            let limit = if position != ZonePosition::Bottom && other.open {
                (1.0 - other.extent_ratio).max(0.0)
            } else {
                1.0
            };
            if limit <= 0.0 {
                return false;
            }
            self.zones.get_mut(&position).unwrap().extent_ratio =
                (value.clamp(policy.interactive_min_extent, maximum) / maximum).min(limit);
            true
        } else {
            false
        }
    }

    /// ユーザーの境界Dragだけが比率を変え、閾値を越えた側のPanelを閉じる。
    pub(super) fn resize_panel_boundary(
        &mut self,
        position: ZonePosition,
        path: &[usize],
        boundary: usize,
        next: usize,
        delta: f32,
        available: f32,
    ) -> Result<Option<PanelId>, ()> {
        let mut candidate = self.clone();
        let zone = candidate.zones.get_mut(&position).ok_or(())?;
        let policy = crate::zone_policy::PanelConstraints::COMMON;
        let closing = zone.layout.as_mut().ok_or(())?.resize_boundary(
            path,
            (boundary, next),
            delta,
            available,
            policy.interactive_min_extent,
            policy.close_threshold,
        )?;
        if let Some(id) = &closing
            && !zone.set_panel_open(id, false)
        {
            return Err(());
        }
        if !candidate.valid() {
            return Err(());
        }
        *self = candidate;
        Ok(closing)
    }

    pub fn resize_between_panels(
        &mut self,
        position: ZonePosition,
        first: &PanelId,
        second: &PanelId,
        delta: f32,
        available: f32,
    ) -> Result<Option<PanelId>, ()> {
        let mut ids = Vec::new();
        self.zone(position)
            .layout
            .as_ref()
            .ok_or(())?
            .panels(&mut ids);
        let first_index = ids.iter().position(|id| id == first).ok_or(())?;
        let second_index = ids.iter().position(|id| id == second).ok_or(())?;
        if first_index >= second_index {
            return Err(());
        }
        self.resize_panel_boundary(position, &[], first_index, second_index, delta, available)
    }
}
