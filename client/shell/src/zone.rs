//! Zoneの表示状態とPanelを管理する。

use super::panel_layout::{Axis, PanelLayout};
use super::{PanelHost, PanelId, PanelTab};
mod geometry;
use protocol_types::extension_ui::ZonePosition;

type VisualBoundary = (PanelId, PanelId, Axis, (f32, f32, f32, f32), f32);

/// ZoneはPanelの並びと表示状態を所有する。空Panelの閉鎖中だけ一時的に残す。
#[derive(Clone, Debug)]
pub(super) struct Zone {
    pub(super) position: ZonePosition,
    pub(super) layout: Option<PanelLayout>,
    pub(super) panels: std::collections::BTreeMap<PanelId, PanelHost>,
    pub(super) open: bool,
    pub(super) extent_ratio: f32,
    closing: std::collections::BTreeMap<PanelId, client_ui_kit::time::Instant>,
    hiding: std::collections::BTreeMap<PanelId, client_ui_kit::time::Instant>,
    transition: Option<(client_ui_kit::time::Instant, f32, f32)>,
}

impl Zone {
    pub(super) fn new(position: ZonePosition) -> Self {
        Self {
            position,
            layout: None,
            panels: Default::default(),
            open: position == ZonePosition::Main,
            extent_ratio: super::zone_policy::ZonePolicy::for_position(position)
                .default_extent_ratio(),
            closing: Default::default(),
            hiding: Default::default(),
            transition: None,
        }
    }

    /// Zoneの表示切替は各Panelの個別表示状態を変更しない。
    pub(super) fn set_open(&mut self, open: bool) {
        let policy = super::zone_policy::ZonePolicy::for_position(self.position);
        let open = open || !policy.user_closable;
        if self.open != open {
            let now = client_ui_kit::time::Instant::now();
            let from = self.visual_factor(now);
            self.open = open;
            self.transition = Some((now, from, if open { 1.0 } else { 0.0 }));
        }
    }

    pub(super) fn finish_transition_immediately(&mut self) {
        self.transition = None;
    }

    pub(super) fn visual_factor(&self, now: client_ui_kit::time::Instant) -> f32 {
        self.transition
            .map_or(if self.open { 1.0 } else { 0.0 }, |(started, from, to)| {
                let elapsed = now.saturating_duration_since(started).as_secs_f32();
                let progress = (elapsed
                    / super::panel_transition::PANEL_ANIMATION_DURATION.as_secs_f32())
                .clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - progress).powi(3);
                from + (to - from) * eased
            })
    }

    pub(super) fn animating(&self, now: client_ui_kit::time::Instant) -> bool {
        self.transition.is_some_and(|(start, _, _)| {
            now.saturating_duration_since(start) < super::panel_transition::PANEL_ANIMATION_DURATION
        }) || !self.closing.is_empty()
            || !self.hiding.is_empty()
    }

    pub(super) fn hiding_since(&self, id: &PanelId) -> Option<client_ui_kit::time::Instant> {
        self.hiding.get(id).copied()
    }

    pub(super) fn panel_visual_factor(
        &self,
        id: &PanelId,
        now: client_ui_kit::time::Instant,
    ) -> f32 {
        self.closing_since(id)
            .or_else(|| self.hiding_since(id))
            .map_or(1.0, |started| {
                let duration = super::panel_transition::PANEL_ANIMATION_DURATION.as_secs_f32();
                (1.0 - now.saturating_duration_since(started).as_secs_f32() / duration)
                    .clamp(0.0, 1.0)
            })
    }

    pub(super) fn set_panel_open(&mut self, id: &PanelId, open: bool) -> bool {
        if !open && super::zone_policy::ZonePolicy::for_position(self.position).keep_empty_panel {
            return false;
        }
        let Some(panel) = self.panels.get_mut(id) else {
            return false;
        };
        let was_open = panel.open;
        panel.set_open_immediate(open);
        if open {
            self.closing.remove(id);
            self.hiding.remove(id);
        } else if was_open {
            self.hiding
                .entry(id.clone())
                .or_insert_with(client_ui_kit::time::Instant::now);
        }
        if open {
            self.set_open(true);
        } else if self.position != ZonePosition::Main
            && self.panels.values().all(|panel| !panel.open)
        {
            self.set_open(false);
        }
        true
    }

    /// 初回のPanelはZoneに作成し、既存Panelの端への追加は同じZone内に限定する。
    pub(super) fn add_panel(
        &mut self,
        id: PanelId,
        tabs: Vec<PanelTab>,
        at: Option<(&PanelId, Axis, bool)>,
    ) -> bool {
        let policy = super::zone_policy::ZonePolicy::for_position(self.position);
        if (tabs.is_empty() && !policy.keep_empty_panel)
            || self.panels.contains_key(&id)
            || policy
                .max_panels
                .is_some_and(|max| self.panels.len() >= max)
        {
            return false;
        }
        if let Some((target, axis, before)) = at {
            if !policy.can_add(self.panels.len()) || policy.growth() != Some((axis, before)) {
                return false;
            }
            let mut ids = Vec::new();
            if let Some(layout) = &self.layout {
                layout.panels(&mut ids);
            }
            let end = if before { ids.first() } else { ids.last() };
            if end != Some(target) {
                return false;
            }
        }
        match (&mut self.layout, at) {
            (None, None) => self.layout = Some(PanelLayout::Panel(id.clone())),
            (Some(layout), Some((target, axis, before))) => {
                if !layout.insert_at_edge(target, id.clone(), axis, before) {
                    return false;
                }
            }
            _ => return false,
        }
        self.panels.insert(id, PanelHost::new(tabs, true));
        self.set_open(true);
        true
    }

    /// 最後のTabの移動後は閉鎖中として保持し、描画側が遷移終了後に除去する。
    pub(super) fn begin_empty_close(
        &mut self,
        id: &PanelId,
        now: client_ui_kit::time::Instant,
    ) -> bool {
        if super::zone_policy::ZonePolicy::for_position(self.position).keep_empty_panel {
            return false;
        }
        if !self
            .panels
            .get(id)
            .is_some_and(|panel| panel.tabs.is_empty())
        {
            return false;
        }
        self.closing.entry(id.clone()).or_insert(now);
        if self.position != ZonePosition::Main
            && self.panels.iter().all(|(panel_id, panel)| {
                panel_id == id || !panel.open || self.closing.contains_key(panel_id)
            })
        {
            self.set_open(false);
        }
        true
    }

    pub(super) fn closing_since(&self, id: &PanelId) -> Option<client_ui_kit::time::Instant> {
        self.closing.get(id).copied()
    }

    pub(super) fn cancel_empty_close(&mut self, id: &PanelId) {
        self.closing.remove(id);
    }

    pub(super) fn closing_ids(&self) -> Vec<PanelId> {
        self.closing.keys().cloned().collect()
    }

    pub(super) fn finish_animations(&mut self, now: client_ui_kit::time::Instant) {
        let duration = super::panel_transition::PANEL_ANIMATION_DURATION;
        self.hiding
            .retain(|_, started| now.saturating_duration_since(*started) < duration);
        if self
            .transition
            .is_some_and(|(started, _, _)| now.saturating_duration_since(started) >= duration)
        {
            self.transition = None;
        }
    }

    /// 閉鎖中にTabが再追加された場合はそのPanelを保持する。
    pub(super) fn finish_empty_close(&mut self, id: &PanelId) -> bool {
        if super::zone_policy::ZonePolicy::for_position(self.position).keep_empty_panel {
            return false;
        }
        if !self.closing.contains_key(id) {
            return false;
        }
        if !self
            .panels
            .get(id)
            .is_some_and(|panel| panel.tabs.is_empty())
        {
            self.closing.remove(id);
            return false;
        }
        if matches!(&self.layout, Some(PanelLayout::Panel(current)) if current == id) {
            self.layout = None;
        } else if !self.layout.as_mut().is_some_and(|layout| layout.remove(id)) {
            return false;
        }
        self.closing.remove(id);
        self.hiding.remove(id);
        self.panels.remove(id);
        if self.panels.values().all(|panel| !panel.open) && self.position != ZonePosition::Main {
            self.set_open(false);
        }
        true
    }

    pub(super) fn valid(&self) -> bool {
        let policy = super::zone_policy::ZonePolicy::for_position(self.position);
        if !policy.accepts_count(self.panels.len()) || (policy.required && !self.open) {
            return false;
        }
        if !self.extent_ratio.is_finite() || self.extent_ratio <= 0.0 || self.extent_ratio > 1.0 {
            return false;
        }
        let mut ids = Vec::new();
        if let Some(layout) = &self.layout {
            if !layout.valid() {
                return false;
            }
            if let PanelLayout::Arrangement { axis, children, .. } = layout
                && (policy
                    .growth()
                    .is_none_or(|(expected, _)| expected != *axis)
                    || children
                        .iter()
                        .any(|child| !matches!(child, PanelLayout::Panel(_))))
            {
                return false;
            }
            layout.panels(&mut ids);
        }
        ids.len() == self.panels.len()
            && ids.iter().all(|id| {
                self.panels.get(id).is_some_and(|panel| {
                    (policy.keep_empty_panel
                        || !panel.tabs.is_empty()
                        || self.closing.contains_key(id))
                        && (!policy.required || panel.open)
                        && panel
                            .active
                            .as_ref()
                            .is_none_or(|tab| panel.tabs.contains(tab))
                })
            })
            && self.closing.keys().all(|id| self.panels.contains_key(id))
    }

    /// 遷移中の空Panelは永続状態から除く。閉鎖中の見た目は実行時状態のみ。
    pub(super) fn capture(&self) -> client_state::ZoneViewState {
        let mut stable = self.clone();
        let closing = stable.closing.keys().cloned().collect::<Vec<_>>();
        for id in closing {
            stable.finish_empty_close(&id);
        }
        client_state::ZoneViewState {
            position: super::layout::zone_position_name(stable.position).to_owned(),
            open: stable.open,
            extent_ratio: stable.extent_ratio,
            layout: stable.layout.as_ref().map(PanelLayout::capture),
            panels: stable
                .panels
                .iter()
                .map(|(id, panel)| client_state::ZonePanelViewState {
                    id: id.as_str(),
                    tabs: panel
                        .tabs
                        .iter()
                        .map(super::layout::serialize_tab)
                        .collect(),
                    pinned_tabs: panel
                        .tabs
                        .iter()
                        .filter(|tab| panel.pinned.contains(*tab))
                        .map(super::layout::serialize_tab)
                        .collect(),
                    active_tab: panel.active.as_ref().map(super::layout::serialize_tab),
                    open: panel.requested_open(),
                })
                .collect(),
        }
    }

    /// 不正な配置は候補全体を拒否し、利用できないTabだけを取り除く。
    pub(super) fn restore<F>(saved: &client_state::ZoneViewState, parse_tab: &mut F) -> Option<Self>
    where
        F: FnMut(&client_state::TabRef) -> Option<PanelTab>,
    {
        let position = super::layout::zone_position(&saved.position)?;
        if super::layout::zone_position_name(position) != saved.position
            || !saved.extent_ratio.is_finite()
            || saved.extent_ratio <= 0.0
            || saved.extent_ratio > 1.0
        {
            return None;
        }
        let layout = match &saved.layout {
            Some(layout) => Some(PanelLayout::restore(layout)?),
            None => None,
        };
        let mut panels = std::collections::BTreeMap::new();
        let mut seen = std::collections::HashSet::new();
        for item in &saved.panels {
            let id = PanelId::parse(&item.id)?;
            let mut tabs = Vec::new();
            for raw in &item.tabs {
                let Some(tab) = parse_tab(raw) else { continue };
                if !seen.insert(tab.instance_id()) {
                    return None;
                }
                tabs.push(tab);
            }
            let active = item
                .active_tab
                .as_ref()
                .and_then(&mut *parse_tab)
                .filter(|tab| tabs.contains(tab))
                .or_else(|| tabs.first().cloned());
            let mut panel = PanelHost::new(tabs, item.open);
            panel.active = active;
            let pinned = panel
                .tabs
                .iter()
                .filter(|tab| {
                    item.pinned_tabs
                        .iter()
                        .any(|reference| super::layout::tab_refers_to(reference, tab))
                })
                .cloned()
                .collect::<Vec<_>>();
            for tab in pinned {
                panel.set_pinned(&tab, true);
            }
            panel.set_open_immediate(item.open);
            if panels.insert(id, panel).is_some() {
                return None;
            }
        }
        let mut zone = Self {
            position,
            layout,
            panels,
            open: saved.open,
            extent_ratio: saved.extent_ratio,
            closing: Default::default(),
            hiding: Default::default(),
            transition: None,
        };
        let mut ids = Vec::new();
        if let Some(layout) = &zone.layout {
            if !layout.valid() {
                return None;
            }
            layout.panels(&mut ids);
        }
        if ids.len() != zone.panels.len() || ids.iter().any(|id| !zone.panels.contains_key(id)) {
            return None;
        }
        let empty = zone
            .panels
            .iter()
            .filter(|(_, panel)| {
                panel.tabs.is_empty()
                    && !super::zone_policy::ZonePolicy::for_position(position).keep_empty_panel
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in empty {
            zone.begin_empty_close(&id, client_ui_kit::time::Instant::now());
            zone.finish_empty_close(&id);
        }
        zone.valid().then_some(zone)
    }
}
