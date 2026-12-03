use super::{PanelId, VisualBoundary, Zone};
use crate::panel_layout::{Axis, PanelLayout};

impl Zone {
    pub(crate) fn available_for_resize(
        &self,
        path: &[usize],
        extent: f32,
        gap: f32,
    ) -> Option<f32> {
        if !extent.is_finite() || !gap.is_finite() || extent <= 0.0 || gap < 0.0 {
            return None;
        }
        let PanelLayout::Arrangement {
            children, weights, ..
        } = self.layout.as_ref()?.at_path(path)?
        else {
            return None;
        };
        let flags = children
            .iter()
            .map(|child| {
                child.any_visible(&|id| self.panels.get(id).is_some_and(|panel| panel.open))
            })
            .collect::<Vec<_>>();
        let visible = flags.iter().filter(|visible| **visible).count();
        let sum = weights
            .iter()
            .zip(flags)
            .filter_map(|(weight, visible)| visible.then_some(*weight))
            .sum::<f32>();
        let result = extent - gap * visible.saturating_sub(1) as f32;
        (result > 0.0 && sum.is_finite() && sum > 0.0).then_some(result / sum)
    }

    /// GPUIのflex配分と同じ比率で、追加候補の最小サイズを検査する。
    pub(crate) fn allocations(
        &self,
        size: (f32, f32),
        gap: f32,
    ) -> Option<std::collections::BTreeMap<PanelId, (f32, f32)>> {
        let mut result = std::collections::BTreeMap::new();
        let minimum = crate::zone_policy::PanelConstraints::COMMON.constrained_min_extent;
        if !size.0.is_finite() || !size.1.is_finite() || size.0 < minimum || size.1 < minimum {
            return None;
        }
        if let Some(layout) = &self.layout {
            layout.allocated_sizes(
                size,
                gap,
                &|id| {
                    self.open
                        && !self.closing.contains_key(id)
                        && self.panels.get(id).is_some_and(|panel| panel.open)
                },
                &mut result,
            )?;
        }
        Some(result)
    }

    pub(crate) fn visual_panel_rect(
        &self,
        id: &PanelId,
        size: (f32, f32),
        gap: f32,
    ) -> Option<(f32, f32, f32, f32)> {
        self.layout
            .as_ref()?
            .panel_rect(id, (0.0, 0.0, size.0, size.1), gap, &|id| {
                self.panels.get(id).is_some_and(|panel| panel.open)
                    || self.closing.contains_key(id)
                    || self.hiding.contains_key(id)
            })
    }

    pub(crate) fn visual_boundaries(&self, size: (f32, f32), gap: f32) -> Vec<VisualBoundary> {
        let Some(layout) = &self.layout else {
            return Vec::new();
        };
        let Some((axis, _)) = crate::zone_policy::ZonePolicy::for_position(self.position).growth()
        else {
            return Vec::new();
        };
        if !self.closing.is_empty() || !self.hiding.is_empty() {
            return Vec::new();
        }
        let mut ids = Vec::new();
        layout.panels(&mut ids);
        let visible = ids
            .into_iter()
            .filter_map(|id| {
                self.visual_panel_rect(&id, size, gap)
                    .map(|rect| (id, rect))
            })
            .collect::<Vec<_>>();
        let extent = match axis {
            Axis::Horizontal => size.0,
            Axis::Vertical => size.1,
        };
        let Some(available) = self.available_for_resize(&[], extent, gap) else {
            return Vec::new();
        };
        visible
            .windows(2)
            .map(|pair| {
                let first = &pair[0];
                let second = &pair[1];
                let rect = match axis {
                    Axis::Horizontal => (
                        first.1.0 + first.1.2,
                        0.0,
                        (second.1.0 - first.1.0 - first.1.2).max(0.0),
                        size.1,
                    ),
                    Axis::Vertical => (
                        0.0,
                        first.1.1 + first.1.3,
                        size.0,
                        (second.1.1 - first.1.1 - first.1.3).max(0.0),
                    ),
                };
                (first.0.clone(), second.0.clone(), axis, rect, available)
            })
            .collect()
    }
}
