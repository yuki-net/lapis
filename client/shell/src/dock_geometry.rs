//! 保存済みの比率とWindow寸法から、描画・操作で共有する矩形を計算する。

use client_ui_kit::time::Instant;
use std::collections::BTreeMap;

use super::PanelDrop;
use super::panel_layout::Axis;
use super::panel_layout::{EdgeCandidate, PanelEdge, insertion_edges, nearest_edge};
use super::{DockLayout, PanelId};
use protocol_types::extension_ui::ZonePosition;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DockRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl DockRect {
    pub fn offset(self, x: f32, y: f32) -> Self {
        Self {
            x: self.x + x,
            y: self.y + y,
            ..self
        }
    }
}

/// パネル外バーから Dock へ渡す実測値。アニメーション中の値をそのまま使う。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChromeMetrics {
    pub frame_top: f32,
    pub top_height: f32,
    pub footer_height: f32,
    pub padding: f32,
}

impl Default for ChromeMetrics {
    fn default() -> Self {
        Self {
            frame_top: (f32::from(client_ui_kit::tokens::size::TITLE_BAR_HEIGHT)
                + f32::from(client_ui_kit::tokens::size::HEADER_BUTTON))
                / 2.0
                + f32::from(client_ui_kit::tokens::spacing::XS),
            top_height: f32::from(client_ui_kit::tokens::size::TITLE_BAR_HEIGHT),
            footer_height: f32::from(client_ui_kit::tokens::size::STATUS_BAR_HEIGHT),
            padding: f32::from(client_ui_kit::tokens::spacing::GAP),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DockGeometry {
    pub frame: DockRect,
    /// 上バーを差し引いた本体の上端余白。描画側はこの値だけを上へ詰める。
    pub frame_margin: f32,
    pub zones: BTreeMap<ZonePosition, DockRect>,
    pub panels: BTreeMap<PanelId, DockRect>,
    pub panel_boundaries: Vec<PanelBoundary>,
    pub gap: f32,
}

#[derive(Clone, Debug)]
pub struct PanelBoundary {
    pub zone: ZonePosition,
    pub first: PanelId,
    pub second: PanelId,
    pub axis: Axis,
    pub rect: DockRect,
    pub available: f32,
}

impl DockGeometry {
    pub fn drop_target(
        layout: &DockLayout,
        panels: impl Iterator<Item = (PanelId, DockRect)>,
        zones: impl Iterator<Item = (ZonePosition, DockRect)>,
        point: (f32, f32),
    ) -> Option<PanelDrop> {
        let mut edges = Vec::new();
        let mut faces = Vec::new();
        for (id, rect) in panels {
            let Some(panel) = layout.panel(&id) else {
                continue;
            };
            let Some(position) = layout.zone_for_panel(&id) else {
                continue;
            };
            if !panel.open || !layout.zone_open(position) || rect.width <= 0.0 || rect.height <= 0.0
            {
                continue;
            }
            if layout.can_add_panel(position) && layout.growth_panel(position).as_ref() == Some(&id)
            {
                for &edge in insertion_edges(position) {
                    let (start, end) = match edge {
                        PanelEdge::Left => ((rect.x, rect.y), (rect.x, rect.y + rect.height)),
                        PanelEdge::Right => (
                            (rect.x + rect.width, rect.y),
                            (rect.x + rect.width, rect.y + rect.height),
                        ),
                        PanelEdge::Top => ((rect.x, rect.y), (rect.x + rect.width, rect.y)),
                    };
                    edges.push(EdgeCandidate {
                        panel: id.clone(),
                        edge,
                        start,
                        end,
                    });
                }
            }
            if point.0 >= rect.x
                && point.1 >= rect.y
                && point.0 < rect.x + rect.width
                && point.1 < rect.y + rect.height
            {
                faces.push(id);
            }
        }
        faces.sort();
        nearest_edge(
            &edges,
            point,
            f32::from(client_ui_kit::tokens::spacing::GAP) * 2.5,
        )
        .map(|candidate| PanelDrop::Edge {
            panel: candidate.panel.clone(),
            edge: candidate.edge,
        })
        .or_else(|| faces.into_iter().next().map(PanelDrop::Into))
        .or_else(|| {
            zones
                .filter(|(position, rect)| {
                    layout.zone_open(*position)
                        && !layout.zone_has_panels(*position)
                        && point.0 >= rect.x
                        && point.1 >= rect.y
                        && point.0 < rect.x + rect.width
                        && point.1 < rect.y + rect.height
                })
                .map(|(position, _)| PanelDrop::IntoZone(position))
                .next()
        })
    }

    /// Window縮小はこの値だけを変え、保存比率や開閉状態は更新しない。
    #[cfg(test)]
    pub fn calculate(
        layout: &DockLayout,
        viewport: (f32, f32),
        detached: bool,
        spans: (bool, bool),
        now: Instant,
    ) -> Self {
        Self::calculate_with_chrome(
            layout,
            viewport,
            detached,
            spans,
            ChromeMetrics::default(),
            now,
        )
    }

    /// パネル外バーの現在高さと余白を反映して矩形を計算する。
    pub fn calculate_with_chrome(
        layout: &DockLayout,
        viewport: (f32, f32),
        detached: bool,
        spans: (bool, bool),
        chrome: ChromeMetrics,
        now: Instant,
    ) -> Self {
        let width = if viewport.0.is_finite() {
            viewport.0.max(0.0)
        } else {
            0.0
        };
        let height = if viewport.1.is_finite() {
            viewport.1.max(0.0)
        } else {
            0.0
        };
        // ボタンはタイトルバーの中央。ボタン下のPopup間隔とアイランド上端を揃える。
        let header = chrome.frame_top.max(0.0).min(height);
        let footer = chrome
            .footer_height
            .max(0.0)
            .min((height - header).max(0.0));
        let frame = DockRect {
            x: 0.0,
            y: header,
            width,
            height: (height - header - footer).max(0.0),
        };
        let padding = chrome.padding.max(0.0).min(width / 2.0);
        let gap = f32::from(client_ui_kit::tokens::spacing::GAP);
        let inner_x = padding;
        let inner_width = (width - padding * 2.0).max(0.0);
        let factor = |position| {
            if super::zone_policy::ZonePolicy::for_position(position).sizing
                == super::zone_policy::ZoneSizing::FillRemaining
            {
                1.0
            } else if detached {
                0.0
            } else {
                layout.zone(position).visual_factor(now).clamp(0.0, 1.0)
            }
        };
        let lf = factor(ZonePosition::Left);
        let rf = factor(ZonePosition::Right);
        let bf = factor(ZonePosition::Bottom);
        let horizontal_count = usize::from(lf > 0.0) + usize::from(rf > 0.0);
        let horizontal_gap = if horizontal_count == 0 {
            0.0
        } else {
            gap.min(inner_width / horizontal_count as f32)
        };
        let available_width = (inner_width - horizontal_gap * horizontal_count as f32).max(0.0);
        let mut left_ratio = layout.zone(ZonePosition::Left).extent_ratio * lf;
        let mut right_ratio = layout.zone(ZonePosition::Right).extent_ratio * rf;
        let sum = left_ratio + right_ratio;
        if sum > 1.0 {
            left_ratio /= sum;
            right_ratio /= sum;
        }
        let constrained = |position| {
            super::zone_policy::ZonePolicy::for_position(position).constrained_min_extent
        };
        let left_width = (available_width * left_ratio)
            .max(constrained(ZonePosition::Left).min(available_width) * lf);
        let right_width = (available_width * right_ratio)
            .max(constrained(ZonePosition::Right).min(available_width) * rf);
        let main_width = (available_width - left_width - right_width).max(0.0);
        let main_x = inner_x + left_width + if lf > 0.0 { horizontal_gap } else { 0.0 };
        let right_x = main_x + main_width + if rf > 0.0 { horizontal_gap } else { 0.0 };
        let vertical_gap = if bf > 0.0 { gap.min(frame.height) } else { 0.0 };
        let available_height = (frame.height - vertical_gap).max(0.0);
        let bottom_height = (available_height
            * (layout.zone(ZonePosition::Bottom).extent_ratio * bf).min(1.0))
        .max(constrained(ZonePosition::Bottom).min(available_height) * bf);
        let top_height = (available_height - bottom_height).max(0.0);
        let span_left = bf > 0.0 && lf > 0.0 && spans.0;
        let span_right = bf > 0.0 && rf > 0.0 && spans.1;
        let mut zones = BTreeMap::new();
        zones.insert(
            ZonePosition::Main,
            DockRect {
                x: main_x,
                y: 0.0,
                width: main_width,
                height: top_height,
            }
            .offset(frame.x, frame.y),
        );
        if lf > 0.0 {
            zones.insert(
                ZonePosition::Left,
                DockRect {
                    x: inner_x,
                    y: 0.0,
                    width: left_width,
                    height: if span_left { top_height } else { frame.height },
                }
                .offset(frame.x, frame.y),
            );
        }
        if rf > 0.0 {
            zones.insert(
                ZonePosition::Right,
                DockRect {
                    x: right_x,
                    y: 0.0,
                    width: right_width,
                    height: if span_right { top_height } else { frame.height },
                }
                .offset(frame.x, frame.y),
            );
        }
        if bf > 0.0 {
            let x = if span_left { inner_x } else { main_x };
            let end = if span_right {
                inner_x + inner_width
            } else {
                main_x + main_width
            };
            zones.insert(
                ZonePosition::Bottom,
                DockRect {
                    x,
                    y: top_height + vertical_gap,
                    width: (end - x).max(0.0),
                    height: bottom_height,
                }
                .offset(frame.x, frame.y),
            );
        }
        let mut geometry = Self::from_zones(layout, frame, zones, gap);
        geometry.frame_margin = chrome.frame_top - chrome.top_height;
        geometry
    }

    pub fn reflow(&self, layout: &DockLayout) -> Self {
        let mut geometry = Self::from_zones(layout, self.frame, self.zones.clone(), self.gap);
        geometry.frame_margin = self.frame_margin;
        geometry
    }

    pub fn zone_resize(&self, position: ZonePosition, x: f32, y: f32) -> Option<(f32, f32)> {
        let main = self.zones.get(&ZonePosition::Main)?;
        let left = self.zones.get(&ZonePosition::Left);
        let right = self.zones.get(&ZonePosition::Right);
        let bottom = self.zones.get(&ZonePosition::Bottom);
        let available_width =
            main.width + left.map_or(0.0, |r| r.width) + right.map_or(0.0, |r| r.width);
        match position {
            ZonePosition::Left => Some((x - left?.x - self.gap / 2.0, available_width)),
            ZonePosition::Right => Some((
                right?.x + right?.width - x - self.gap / 2.0,
                available_width,
            )),
            ZonePosition::Bottom => Some((
                bottom?.y + bottom?.height - y - self.gap / 2.0,
                main.height + bottom?.height,
            )),
            ZonePosition::Main => None,
        }
    }

    #[cfg(test)]
    pub fn single_zone(layout: &DockLayout, position: ZonePosition, size: (f32, f32)) -> Self {
        let frame = DockRect {
            x: 0.0,
            y: 0.0,
            width: size.0.max(0.0),
            height: size.1.max(0.0),
        };
        Self::from_zones(
            layout,
            frame,
            BTreeMap::from([(position, frame)]),
            f32::from(client_ui_kit::tokens::spacing::GAP),
        )
    }

    fn from_zones(
        layout: &DockLayout,
        frame: DockRect,
        zones: BTreeMap<ZonePosition, DockRect>,
        gap: f32,
    ) -> Self {
        let mut panels = BTreeMap::new();
        let mut panel_boundaries = Vec::new();
        for (position, rect) in &zones {
            let zone = layout.zone(*position);
            for id in layout.panel_ids().into_iter().filter(|id| {
                layout
                    .zone_for_panel(id)
                    .is_some_and(|zone| zone == *position)
            }) {
                if let Some((x, y, width, height)) =
                    zone.visual_panel_rect(&id, (rect.width, rect.height), gap)
                {
                    panels.insert(
                        id,
                        DockRect {
                            x: rect.x + x,
                            y: rect.y + y,
                            width,
                            height,
                        },
                    );
                }
            }
            panel_boundaries.extend(
                zone.visual_boundaries((rect.width, rect.height), gap)
                    .into_iter()
                    .map(|(first, second, axis, local, available)| PanelBoundary {
                        zone: *position,
                        first,
                        second,
                        axis,
                        rect: DockRect {
                            x: rect.x + local.0,
                            y: rect.y + local.1,
                            width: local.2,
                            height: local.3,
                        },
                        available,
                    }),
            );
        }
        Self {
            frame,
            frame_margin: 0.0,
            zones,
            panels,
            panel_boundaries,
            gap,
        }
    }
}

#[cfg(test)]
mod tests;
