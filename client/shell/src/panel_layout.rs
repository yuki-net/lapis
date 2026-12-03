//! Zone内のPanel順序と比率。ViewやResourceの寿命は扱わない。

use protocol_types::extension_ui::ZonePosition;

use super::PanelId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum PanelLayout {
    Panel(PanelId),
    Arrangement {
        axis: Axis,
        children: Vec<PanelLayout>,
        weights: Vec<f32>,
    },
}

/// 対象のPanelに紐付く端。Zone境界の両側から所属を推測しない。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PanelEdge {
    Left,
    Right,
    Top,
}

/// Tab Drag中だけ利用するPanel自身の端。通常のZone Resizeは変更しない。
pub(super) fn insertion_edges(position: ZonePosition) -> &'static [PanelEdge] {
    match super::zone_policy::ZonePolicy::for_position(position).growth_edge {
        Some(PanelEdge::Left) => &[PanelEdge::Left],
        Some(PanelEdge::Right) => &[PanelEdge::Right],
        Some(PanelEdge::Top) => &[PanelEdge::Top],
        None => &[],
    }
}

/// 非表示を除き、縮小可能な境界幅を差し引いて表示領域を分配する。
/// 描画のための計算であり保存された比率は変更しない。
pub(super) fn allocate(
    weights: &[f32],
    visible: &[bool],
    extent: f32,
    gap: f32,
) -> Option<Vec<f32>> {
    if weights.len() != visible.len()
        || !extent.is_finite()
        || !gap.is_finite()
        || gap < 0.0
        || weights
            .iter()
            .any(|weight| !weight.is_finite() || *weight <= 0.0)
    {
        return None;
    }
    let active = visible.iter().filter(|value| **value).count();
    let sum: f32 = weights
        .iter()
        .zip(visible)
        .filter(|(_, visible)| **visible)
        .map(|(weight, _)| weight)
        .sum();
    if !sum.is_finite() {
        return None;
    }
    let content = (extent.max(0.0) - gap * active.saturating_sub(1) as f32).max(0.0);
    Some(
        weights
            .iter()
            .zip(visible)
            .map(|(weight, visible)| {
                if *visible && sum > 0.0 {
                    content * (*weight / sum)
                } else {
                    0.0
                }
            })
            .collect(),
    )
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct EdgeCandidate {
    pub panel: PanelId,
    pub edge: PanelEdge,
    /// 境界線の始点と終点。論理pixel座標。
    pub start: (f32, f32),
    pub end: (f32, f32),
}

/// 最短距離で選び、同距離ならPanel IDと端の順序で安定させる。
pub(super) fn nearest_edge(
    candidates: &[EdgeCandidate],
    point: (f32, f32),
    hit_radius: f32,
) -> Option<&EdgeCandidate> {
    if !point.0.is_finite() || !point.1.is_finite() || !hit_radius.is_finite() || hit_radius < 0.0 {
        return None;
    }
    candidates
        .iter()
        .filter_map(|candidate| {
            let (x1, y1) = candidate.start;
            let (x2, y2) = candidate.end;
            if ![x1, y1, x2, y2].iter().all(|v| v.is_finite()) {
                return None;
            }
            let (dx, dy) = (x2 - x1, y2 - y1);
            let length_squared = dx * dx + dy * dy;
            if !length_squared.is_finite() || length_squared <= 0.0 {
                return None;
            }
            let t = (((point.0 - x1) * dx + (point.1 - y1) * dy) / length_squared).clamp(0.0, 1.0);
            let distance = (point.0 - (x1 + t * dx)).hypot(point.1 - (y1 + t * dy));
            (distance.is_finite() && distance <= hit_radius).then_some((candidate, distance))
        })
        .min_by(|(a, da), (b, db)| {
            da.total_cmp(db)
                .then_with(|| a.panel.cmp(&b.panel))
                .then_with(|| a.edge.cmp(&b.edge))
        })
        .map(|(candidate, _)| candidate)
}

impl PanelLayout {
    pub(super) fn at_path(&self, path: &[usize]) -> Option<&Self> {
        let mut node = self;
        for &index in path {
            let Self::Arrangement { children, .. } = node else {
                return None;
            };
            node = children.get(index)?;
        }
        Some(node)
    }

    pub(super) fn any_visible(&self, visible: &impl Fn(&PanelId) -> bool) -> bool {
        match self {
            Self::Panel(id) => visible(id),
            Self::Arrangement { children, .. } => {
                children.iter().any(|child| child.any_visible(visible))
            }
        }
    }

    pub(super) fn allocated_sizes(
        &self,
        size: (f32, f32),
        gap: f32,
        visible: &impl Fn(&PanelId) -> bool,
        result: &mut std::collections::BTreeMap<PanelId, (f32, f32)>,
    ) -> Option<()> {
        match self {
            Self::Panel(id) => {
                if visible(id) {
                    result.insert(id.clone(), size);
                }
            }
            Self::Arrangement {
                axis,
                children,
                weights,
            } => {
                let flags = children
                    .iter()
                    .map(|child| child.any_visible(visible))
                    .collect::<Vec<_>>();
                let extent = match axis {
                    Axis::Horizontal => size.0,
                    Axis::Vertical => size.1,
                };
                let lengths = allocate(weights, &flags, extent, gap)?;
                for (child, length) in children.iter().zip(lengths) {
                    let child_size = match axis {
                        Axis::Horizontal => (length, size.1),
                        Axis::Vertical => (size.0, length),
                    };
                    child.allocated_sizes(child_size, gap, visible, result)?;
                }
            }
        }
        Some(())
    }

    pub(super) fn panel_rect(
        &self,
        target: &PanelId,
        rect: (f32, f32, f32, f32),
        gap: f32,
        visible: &impl Fn(&PanelId) -> bool,
    ) -> Option<(f32, f32, f32, f32)> {
        match self {
            Self::Panel(id) => (id == target && visible(id)).then_some(rect),
            Self::Arrangement {
                axis,
                children,
                weights,
            } => {
                let flags = children
                    .iter()
                    .map(|child| child.any_visible(visible))
                    .collect::<Vec<_>>();
                let count = flags.iter().filter(|flag| **flag).count();
                let extent = match axis {
                    Axis::Horizontal => rect.2,
                    Axis::Vertical => rect.3,
                };
                let lengths = allocate(weights, &flags, extent, gap)?;
                let actual_gap = if count > 1 {
                    gap.min(extent.max(0.0) / (count - 1) as f32)
                } else {
                    0.0
                };
                let mut cursor = 0.0;
                let mut previous = false;
                for ((child, length), shown) in children.iter().zip(lengths).zip(flags) {
                    if !shown {
                        continue;
                    }
                    if previous {
                        cursor += actual_gap;
                    }
                    let child_rect = match axis {
                        Axis::Horizontal => (rect.0 + cursor, rect.1, length, rect.3),
                        Axis::Vertical => (rect.0, rect.1 + cursor, rect.2, length),
                    };
                    if let Some(found) = child.panel_rect(target, child_rect, gap, visible) {
                        return Some(found);
                    }
                    cursor += length;
                    previous = true;
                }
                None
            }
        }
    }
    pub(super) fn capture(&self) -> client_state::PanelLayoutViewState {
        match self {
            Self::Panel(id) => client_state::PanelLayoutViewState::Panel { id: id.as_str() },
            Self::Arrangement {
                axis,
                children,
                weights,
            } => client_state::PanelLayoutViewState::Arrangement {
                direction: match axis {
                    Axis::Horizontal => "horizontal",
                    Axis::Vertical => "vertical",
                }
                .to_owned(),
                children: children.iter().map(Self::capture).collect(),
                weights: weights.clone(),
            },
        }
    }

    pub(super) fn restore(saved: &client_state::PanelLayoutViewState) -> Option<Self> {
        match saved {
            client_state::PanelLayoutViewState::Panel { id } => {
                Some(Self::Panel(PanelId::parse(id)?))
            }
            client_state::PanelLayoutViewState::Arrangement {
                direction,
                children,
                weights,
            } => Some(Self::Arrangement {
                axis: match direction.as_str() {
                    "horizontal" => Axis::Horizontal,
                    "vertical" => Axis::Vertical,
                    _ => return None,
                },
                children: children
                    .iter()
                    .map(Self::restore)
                    .collect::<Option<Vec<_>>>()?,
                weights: weights.clone(),
            }),
        }
    }
    /// 明示Resizeだけがclose候補を返す。Windowの自動配分からは呼ばない。
    pub(super) fn resize_boundary(
        &mut self,
        path: &[usize],
        pair: (usize, usize),
        delta: f32,
        available: f32,
        min_size: f32,
        close_threshold: f32,
    ) -> Result<Option<PanelId>, ()> {
        if !self.valid()
            || ![delta, available, min_size, close_threshold]
                .iter()
                .all(|v| v.is_finite())
            || available <= 0.0
            || min_size <= 0.0
            || close_threshold < 0.0
        {
            return Err(());
        }
        let (boundary, next) = pair;
        let mut node = self;
        for &index in path {
            let Self::Arrangement { children, .. } = node else {
                return Err(());
            };
            node = children.get_mut(index).ok_or(())?;
        }
        let Self::Arrangement {
            children, weights, ..
        } = node
        else {
            return Err(());
        };
        if next <= boundary || next >= children.len() || weights.len() != children.len() {
            return Err(());
        }
        let first = weights[boundary] * available + delta;
        let second = weights[next] * available - delta;
        if !first.is_finite() || !second.is_finite() {
            return Err(());
        }
        if delta < 0.0
            && first < close_threshold
            && let Self::Panel(id) = &children[boundary]
        {
            return Ok(Some(id.clone()));
        }
        if delta > 0.0
            && second < close_threshold
            && let Self::Panel(id) = &children[next]
        {
            return Ok(Some(id.clone()));
        }
        let combined = first + second;
        if !combined.is_finite() || combined < 2.0 * min_size {
            return Err(());
        }
        let first = first.clamp(min_size, combined - min_size);
        weights[boundary] = first / available;
        weights[next] = (combined - first) / available;
        Ok(None)
    }
    pub(super) fn panels(&self, result: &mut Vec<PanelId>) {
        match self {
            Self::Panel(id) => result.push(id.clone()),
            Self::Arrangement { children, .. } => {
                for child in children {
                    child.panels(result);
                }
            }
        }
    }

    /// 指定Panelの端へ追加する。同方向の並びは一つの配列で保持する。
    pub(super) fn insert_at_edge(
        &mut self,
        panel: &PanelId,
        new_panel: PanelId,
        axis: Axis,
        before: bool,
    ) -> bool {
        match self {
            Self::Panel(id) if id == panel => {
                let old = Self::Panel(id.clone());
                let new = Self::Panel(new_panel);
                *self = Self::Arrangement {
                    axis,
                    children: if before {
                        vec![new, old]
                    } else {
                        vec![old, new]
                    },
                    weights: vec![0.5, 0.5],
                };
                true
            }
            Self::Panel(_) => false,
            Self::Arrangement {
                axis: current,
                children,
                weights,
            } => {
                if *current == axis
                    && let Some(index) = children
                        .iter()
                        .position(|child| matches!(child, Self::Panel(id) if id == panel))
                {
                    children.insert(index + usize::from(!before), Self::Panel(new_panel));
                    *weights = vec![1.0 / children.len() as f32; children.len()];
                    return true;
                }
                children
                    .iter_mut()
                    .any(|child| child.insert_at_edge(panel, new_panel.clone(), axis, before))
            }
        }
    }

    /// 空になったPanelを閉じ、残り一つなら内部の配置を畳む。
    pub(super) fn remove(&mut self, panel: &PanelId) -> bool {
        let Self::Arrangement {
            children, weights, ..
        } = self
        else {
            return false;
        };
        if let Some(index) = children
            .iter()
            .position(|child| matches!(child, Self::Panel(id) if id == panel))
        {
            children.remove(index);
            weights.remove(index);
            if children.len() == 1 {
                *self = children.remove(0);
            } else {
                let sum: f32 = weights.iter().sum();
                if sum > 0.0 {
                    for weight in weights {
                        *weight /= sum;
                    }
                }
            }
            return true;
        }
        children.iter_mut().any(|child| child.remove(panel))
    }

    pub(super) fn valid(&self) -> bool {
        fn check(node: &PanelLayout, seen: &mut std::collections::BTreeSet<PanelId>) -> bool {
            match node {
                PanelLayout::Panel(id) => seen.insert(id.clone()),
                PanelLayout::Arrangement {
                    children, weights, ..
                } => {
                    children.len() >= 2
                        && children.len() == weights.len()
                        && weights
                            .iter()
                            .all(|value| value.is_finite() && *value > 0.0)
                        && (weights.iter().sum::<f32>() - 1.0).abs() < 0.0001
                        && children.iter().all(|child| check(child, seen))
                }
            }
        }
        check(self, &mut std::collections::BTreeSet::new())
    }
}

#[cfg(test)]
mod tests;
