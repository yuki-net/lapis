use super::super::{PanelTab, zone::Zone};
use super::*;

#[test]
fn zone_closes_only_empty_panels_after_the_transition() {
    let mut zone = Zone::new(ZonePosition::Left);
    let a = PanelId::new(1);
    let b = PanelId::new(2);
    let tab_a = PanelTab::tool("a");
    let tab_b = PanelTab::tool("b");
    assert!(zone.add_panel(a.clone(), vec![tab_a.clone()], None));
    assert!(zone.add_panel(b.clone(), vec![tab_b], Some((&a, Axis::Horizontal, false))));
    assert!(!zone.begin_empty_close(&a, client_ui_kit::time::Instant::now()));
    assert!(zone.panels.get_mut(&a).unwrap().remove(&tab_a));
    let now = client_ui_kit::time::Instant::now();
    assert!(zone.begin_empty_close(&a, now));
    assert_eq!(zone.closing_since(&a), Some(now));
    assert!(zone.valid());
    assert!(zone.finish_empty_close(&a));
    assert!(zone.valid());
    assert_eq!(zone.layout, Some(PanelLayout::Panel(b)));
    assert!(zone.open);
}

#[test]
fn reopening_during_empty_close_keeps_the_panel() {
    let mut zone = Zone::new(ZonePosition::Right);
    let id = PanelId::new(1);
    let tab = PanelTab::tool("a");
    assert!(zone.add_panel(id.clone(), vec![tab.clone()], None));
    assert!(zone.panels.get_mut(&id).unwrap().remove(&tab));
    assert!(zone.begin_empty_close(&id, client_ui_kit::time::Instant::now()));
    zone.panels.get_mut(&id).unwrap().activate_without_open(tab);
    assert!(zone.set_panel_open(&id, true));
    assert!(!zone.finish_empty_close(&id));
    assert!(zone.valid());
    assert!(zone.open);
}

#[test]
fn zone_open_close_preserves_individual_panel_visibility() {
    let mut zone = Zone::new(ZonePosition::Right);
    let a = PanelId::new(1);
    let b = PanelId::new(2);
    assert!(zone.add_panel(a.clone(), vec![PanelTab::tool("a")], None));
    assert!(zone.add_panel(
        b.clone(),
        vec![PanelTab::tool("b")],
        Some((&a, Axis::Horizontal, true))
    ));
    assert!(zone.set_panel_open(&b, false));
    zone.set_open(false);
    assert!(!zone.open);
    assert!(zone.panels[&a].open);
    assert!(!zone.panels[&b].open);
    zone.set_open(true);
    assert!(zone.open);
    assert!(zone.set_panel_open(&a, false));
    assert!(!zone.open);
    assert!(zone.set_panel_open(&b, true));
    assert!(zone.open);
}

#[test]
fn zone_close_and_reopen_animate_without_discarding_panel_state() {
    let mut zone = Zone::new(ZonePosition::Left);
    let id = PanelId::new(1);
    assert!(zone.add_panel(id.clone(), vec![PanelTab::tool("a")], None));
    zone.finish_transition_immediately();
    let start = client_ui_kit::time::Instant::now();
    zone.set_open(false);
    let middle = zone.visual_factor(start + std::time::Duration::from_millis(60));
    assert!(middle > 0.0 && middle < 1.0);
    assert_eq!(
        zone.visual_factor(start + std::time::Duration::from_millis(125)),
        0.0
    );
    assert!(zone.panels.contains_key(&id));
    zone.set_open(true);
    assert!(zone.open);
    assert!(zone.panels[&id].open);
}

#[test]
fn zone_round_trip_keeps_panel_identity_and_omits_closing_empty_panel() {
    let mut zone = Zone::new(ZonePosition::Left);
    let first = PanelId::new(1);
    let second = PanelId::new(2);
    let a = PanelTab::tool("a");
    let b = PanelTab::tool("b");
    assert!(zone.add_panel(first.clone(), vec![a.clone()], None));
    assert!(zone.add_panel(
        second.clone(),
        vec![b.clone()],
        Some((&first, Axis::Horizontal, false))
    ));
    let saved = zone.capture();
    let json = serde_json::to_string(&saved).unwrap();
    let decoded = serde_json::from_str(&json).unwrap();
    let mut parse = |raw: &client_state::TabRef| {
        if matches!(raw, client_state::TabRef::View { id, .. } if id == "shared:a") {
            Some(a.clone())
        } else if matches!(raw, client_state::TabRef::View { id, .. } if id == "shared:b") {
            Some(b.clone())
        } else {
            None
        }
    };
    let restored = Zone::restore(&decoded, &mut parse).unwrap();
    assert_eq!(restored.capture(), saved);
    assert!(zone.panels.get_mut(&first).unwrap().remove(&a));
    assert!(zone.begin_empty_close(&first, client_ui_kit::time::Instant::now()));
    let saved = zone.capture();
    assert_eq!(saved.panels.len(), 1);
    assert_eq!(saved.panels[0].id, second.as_str());
    assert!(Zone::restore(&saved, &mut parse).unwrap().valid());
}

#[test]
fn edge_insertion_balances_multiple_panels_and_removal_collapses() {
    let mut layout = PanelLayout::Panel(PanelId::new(1));
    assert!(layout.insert_at_edge(&PanelId::new(1), PanelId::new(2), Axis::Horizontal, false));
    assert!(layout.insert_at_edge(&PanelId::new(2), PanelId::new(3), Axis::Horizontal, true));
    assert!(layout.insert_at_edge(&PanelId::new(3), PanelId::new(4), Axis::Horizontal, false));
    let mut ids = Vec::new();
    layout.panels(&mut ids);
    assert_eq!(
        ids,
        [1, 3, 4, 2]
            .into_iter()
            .map(PanelId::new)
            .collect::<Vec<_>>()
    );
    assert!(layout.valid());
    for id in [2, 3, 4] {
        assert!(layout.remove(&PanelId::new(id)));
    }
    assert_eq!(layout, PanelLayout::Panel(PanelId::new(1)));
}

#[test]
fn independent_axes_keep_a_valid_arrangement() {
    let mut layout = PanelLayout::Panel(PanelId::new(1));
    assert!(layout.insert_at_edge(&PanelId::new(1), PanelId::new(2), Axis::Horizontal, false));
    assert!(layout.insert_at_edge(&PanelId::new(2), PanelId::new(3), Axis::Vertical, true));
    assert!(layout.valid());
    assert!(layout.remove(&PanelId::new(2)));
    assert!(layout.valid());
}

#[test]
fn nearest_boundary_uses_distance_and_stable_tie_break() {
    let candidates = vec![
        EdgeCandidate {
            panel: PanelId::new(2),
            edge: PanelEdge::Right,
            start: (10.0, 0.0),
            end: (10.0, 100.0),
        },
        EdgeCandidate {
            panel: PanelId::new(1),
            edge: PanelEdge::Top,
            start: (0.0, 10.0),
            end: (100.0, 10.0),
        },
    ];
    assert_eq!(
        nearest_edge(&candidates, (11.0, 30.0), 20.0).unwrap().panel,
        PanelId::new(2)
    );
    assert_eq!(
        nearest_edge(&candidates, (10.0, 10.0), 20.0).unwrap().panel,
        PanelId::new(1)
    );
    assert!(nearest_edge(&candidates, (80.0, 80.0), 20.0).is_none());
    assert!(nearest_edge(&candidates, (f32::NAN, 0.0), 20.0).is_none());
}

#[test]
fn insertion_edges_are_bound_to_the_panel_zone() {
    assert_eq!(insertion_edges(ZonePosition::Left), &[PanelEdge::Right]);
    assert_eq!(insertion_edges(ZonePosition::Right), &[PanelEdge::Left]);
    assert!(insertion_edges(ZonePosition::Main).is_empty());
    assert_eq!(insertion_edges(ZonePosition::Bottom), &[PanelEdge::Top]);
}

#[test]
fn window_shrink_and_visibility_never_change_saved_weights() {
    let weights = [0.2, 0.3, 0.5];
    assert_eq!(
        allocate(&weights, &[true, true, true], 2.0, 8.0),
        Some(vec![0.0, 0.0, 0.0])
    );
    let expanded = allocate(&weights, &[true, false, true], 708.0, 8.0).unwrap();
    assert!((expanded[0] - 200.0).abs() < 0.001);
    assert_eq!(expanded[1], 0.0);
    assert!((expanded[2] - 500.0).abs() < 0.001);
    assert_eq!(weights, [0.2, 0.3, 0.5]);
    assert!(allocate(&weights, &[true, true, true], f32::NAN, 8.0).is_none());
}

#[test]
fn preview_rect_follows_gap_visibility_and_panel_weights() {
    let layout = PanelLayout::Arrangement {
        axis: Axis::Horizontal,
        children: vec![
            PanelLayout::Panel(PanelId::new(1)),
            PanelLayout::Panel(PanelId::new(2)),
            PanelLayout::Panel(PanelId::new(3)),
        ],
        weights: vec![0.25, 0.25, 0.5],
    };
    let visible = |id: &PanelId| *id != PanelId::new(2);
    let rect = layout
        .panel_rect(&PanelId::new(3), (0.0, 0.0, 308.0, 200.0), 8.0, &visible)
        .unwrap();
    assert!((rect.0 - 108.0).abs() < 0.001);
    assert!((rect.2 - 200.0).abs() < 0.001);
    assert!(
        layout
            .panel_rect(&PanelId::new(2), (0.0, 0.0, 308.0, 200.0), 8.0, &visible)
            .is_none()
    );
}

#[test]
fn close_threshold_is_only_evaluated_for_explicit_resize() {
    let mut layout = PanelLayout::Panel(PanelId::new(1));
    assert!(layout.insert_at_edge(&PanelId::new(1), PanelId::new(2), Axis::Horizontal, false));
    let before = layout.clone();
    assert!(
        layout
            .resize_boundary(&[], (0, 1), 0.0, 0.0, 24.0, 12.0)
            .is_err()
    );
    assert_eq!(layout, before);
    assert!(
        layout
            .resize_boundary(&[], (0, 1), 0.0, 20.0, 24.0, 12.0)
            .is_err()
    );
    assert_eq!(layout, before);
    assert_eq!(
        layout.resize_boundary(&[], (0, 1), 1.0, 20.0, 24.0, 12.0),
        Ok(Some(PanelId::new(2)))
    );
    assert_eq!(layout, before);
    assert_eq!(
        layout.resize_boundary(&[], (0, 1), -95.0, 200.0, 24.0, 12.0),
        Ok(Some(PanelId::new(1)))
    );
    assert_eq!(layout, before);
    assert_eq!(
        layout.resize_boundary(&[], (0, 1), 30.0, 200.0, 24.0, 12.0),
        Ok(None)
    );
    assert!(layout.valid());
}

#[test]
fn duplicate_panel_ids_and_invalid_weights_are_rejected() {
    let mut layout = PanelLayout::Arrangement {
        axis: Axis::Horizontal,
        children: vec![
            PanelLayout::Panel(PanelId::new(1)),
            PanelLayout::Panel(PanelId::new(1)),
        ],
        weights: vec![0.5, 0.5],
    };
    assert!(!layout.valid());
    assert!(
        layout
            .resize_boundary(&[], (0, 1), 1.0, 200.0, 24.0, 12.0)
            .is_err()
    );
    if let PanelLayout::Arrangement {
        children, weights, ..
    } = &mut layout
    {
        children[1] = PanelLayout::Panel(PanelId::new(2));
        weights[0] = f32::NAN;
    }
    assert!(!layout.valid());
    assert!(
        layout
            .resize_boundary(&[], (0, 1), 1.0, 200.0, 24.0, 12.0)
            .is_err()
    );
}
