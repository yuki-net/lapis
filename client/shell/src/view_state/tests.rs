#![allow(unused_imports)]
use super::*;
use crate::PanelId;
use client_state::{ZonePanelViewState, ZoneViewState};
use client_ui_kit::layout_profile::LayoutProfile;

/// 寸法を除いた構造。端末ごとに異なる比率を比較から外す。
fn without_dimensions(layout: &ZoneLayoutViewState) -> ZoneLayoutViewState {
    fn strip(layout: &mut PanelLayoutViewState) {
        if let PanelLayoutViewState::Arrangement {
            children, weights, ..
        } = layout
        {
            weights.clear();
            for child in children {
                strip(child);
            }
        }
    }
    let mut structure = layout.clone();
    for zone in &mut structure.zones {
        zone.extent_ratio = 0.0;
        if let Some(layout) = &mut zone.layout {
            strip(layout);
        }
    }
    structure
}

fn shared_structure(shell: &ShellState) -> ZoneLayoutViewState {
    let layout = capture_view_state(shell)
        .for_shared_workbench()
        .layout
        .expect("構造を共有する");
    without_dimensions(&layout)
}

fn zone<'a>(layout: &'a ZoneLayoutViewState, position: &str) -> &'a ZoneViewState {
    layout
        .zones
        .iter()
        .find(|zone| zone.position == position)
        .expect("Zoneを保持する")
}

fn arrangement_weights(layout: &ZoneLayoutViewState, position: &str) -> Vec<f32> {
    match zone(layout, position).layout.as_ref().unwrap() {
        PanelLayoutViewState::Arrangement { weights, .. } => weights.clone(),
        PanelLayoutViewState::Panel { .. } => panic!("配列を保持する"),
    }
}

fn document(id: &str) -> DocumentTab {
    DocumentTab {
        id: protocol_types::editor_core::DocumentId::new(id),
        display_name: id.into(),
        path: None,
        dirty: false,
        external_change: protocol_types::document::ExternalChange::Unchanged,
        encoding: Default::default(),
        active: false,
    }
}

fn main_panel(shell: &ShellState) -> PanelId {
    shell
        .layout
        .first_panel_in_zone(ZonePosition::Main)
        .expect("Mainpanelを保持する")
}

fn tab_order(shell: &ShellState, panel: &PanelId) -> Vec<PanelTab> {
    shell.layout.panel(panel).unwrap().tabs.clone()
}

fn document_ref(id: &str) -> TabRef {
    TabRef::Document {
        id: protocol_types::editor_core::DocumentId::new(id),
    }
}

fn document_set(ids: &[&str]) -> Vec<DocumentTab> {
    ids.iter().map(|id| document(id)).collect()
}

fn panel_view(id: &str, tabs: Vec<TabRef>, open: bool) -> ZonePanelViewState {
    ZonePanelViewState {
        id: id.into(),
        tabs,
        pinned_tabs: Vec::new(),
        active_tab: None,
        open,
    }
}

/// Main 1 Panel、Left 1 Panel、Right は配列、Bottom は空の共有値。
fn shared_layout(
    right_extent: f32,
    right_weights: Vec<f32>,
    main_tabs: Vec<TabRef>,
    right_open: Vec<bool>,
) -> ZoneLayoutViewState {
    let single = |id: &str| Some(PanelLayoutViewState::Panel { id: id.into() });
    ZoneLayoutViewState {
        version: client_state::ZONE_LAYOUT_VERSION,
        zones: vec![
            ZoneViewState {
                position: "main".into(),
                open: true,
                extent_ratio: 1.0,
                layout: single("panel-1"),
                panels: vec![panel_view("panel-1", main_tabs, true)],
            },
            ZoneViewState {
                position: "left".into(),
                open: true,
                extent_ratio: 0.2,
                layout: single("panel-2"),
                panels: vec![panel_view("panel-2", vec![document_ref("doc-c")], true)],
            },
            ZoneViewState {
                position: "right".into(),
                open: true,
                extent_ratio: right_extent,
                layout: Some(PanelLayoutViewState::Arrangement {
                    direction: "horizontal".into(),
                    children: (0..right_weights.len())
                        .map(|index| PanelLayoutViewState::Panel {
                            id: format!("panel-{}", index + 3),
                        })
                        .collect(),
                    weights: right_weights,
                }),
                panels: right_open
                    .iter()
                    .enumerate()
                    .map(|(index, open)| {
                        panel_view(
                            &format!("panel-{}", index + 3),
                            vec![document_ref(match index {
                                0 => "doc-d",
                                1 => "doc-e",
                                _ => "doc-f",
                            })],
                            *open,
                        )
                    })
                    .collect(),
            },
            ZoneViewState {
                position: "bottom".into(),
                open: false,
                extent_ratio: 0.3,
                layout: None,
                panels: Vec::new(),
            },
        ],
        bottom_span_left: false,
        bottom_span_right: false,
    }
}

mod tests_capture;
mod tests_restore;
