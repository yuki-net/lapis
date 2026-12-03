//! ZoneとPanelの配置を所有する。TabはView参照でありResourceを所有しない。

#![allow(clippy::result_unit_err)]

mod drop;
mod model;
mod mutation;
mod persist;
mod query;
mod refs;
mod resize;
#[cfg(test)]
mod tests_drops;
#[cfg(test)]
mod tests_refs;
#[cfg(test)]
mod tests_tabs;
#[cfg(test)]
mod tests_zones;

pub use model::{DockLayout, PanelDrop};
pub use refs::{serialize_tab, tab_refers_to, zone_position, zone_position_name};

use client_ui_kit::time::Instant;
use std::collections::{BTreeMap, HashSet};

use super::panel_layout::{Axis, PanelEdge};
use super::zone::Zone;
use super::{PanelHost, PanelId, PanelTab};
use protocol_types::extension_ui::ZonePosition;

const POSITIONS: [ZonePosition; 4] = [
    ZonePosition::Left,
    ZonePosition::Main,
    ZonePosition::Right,
    ZonePosition::Bottom,
];
