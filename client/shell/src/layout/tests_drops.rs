use super::*;

#[test]
fn panel_edges_add_inside_the_target_zone_and_restore() {
    let mut model = DockLayout::default();
    for position in [
        ZonePosition::Left,
        ZonePosition::Right,
        ZonePosition::Bottom,
    ] {
        let first_tab = PanelTab::tool(format!("first-{position:?}"));
        let moved_tab = PanelTab::tool(format!("second-{position:?}"));
        let first = model.open_tab(position, first_tab).unwrap();
        let source = model.open_tab(position, moved_tab.clone()).unwrap();
        let edge = match position {
            ZonePosition::Left => PanelEdge::Right,
            ZonePosition::Right => PanelEdge::Left,
            ZonePosition::Bottom => PanelEdge::Top,
            ZonePosition::Main => unreachable!(),
        };
        let new_id = model
            .drop_tab(
                &source,
                &moved_tab,
                &PanelDrop::Edge { panel: first, edge },
                (800.0, 600.0),
                Instant::now(),
            )
            .unwrap();
        assert_eq!(model.zone_for_panel(&new_id), Some(position));
        assert!(model.zone(position).panels.len() >= 2);
        assert!(model.valid());
    }
    let saved = model.capture();
    let json = serde_json::to_string(&saved).unwrap();
    let decoded = serde_json::from_str(&json).unwrap();
    let tabs = model
        .zones
        .values()
        .flat_map(|zone| zone.panels.values())
        .flat_map(|panel| panel.tabs.clone())
        .collect::<Vec<_>>();
    let restored = DockLayout::restore(&decoded, |raw| {
        tabs.iter()
            .find(|tab| &super::super::layout::serialize_tab(tab) == raw)
            .cloned()
    })
    .unwrap();
    assert_eq!(restored.capture(), saved);
    assert!(restored.valid());
}

#[test]
fn unavailable_space_rejects_panel_creation_without_changes() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool("extra");
    let source = model.open_tab(ZonePosition::Main, tab.clone()).unwrap();
    let target = model
        .find_tab(&PanelTab::tool(crate::ids::VIEW_FILES))
        .unwrap();
    let before = model.capture();
    assert!(
        model
            .drop_tab(
                &source,
                &tab,
                &PanelDrop::Edge {
                    panel: target,
                    edge: PanelEdge::Right
                },
                (50.0, 200.0),
                Instant::now()
            )
            .is_err()
    );
    assert_eq!(model.capture(), before);
    assert_eq!(model.find_tab(&tab), Some(source));
}

#[test]
fn preview_and_commit_produce_the_same_panel_and_layout() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool("preview");
    let source = model.open_tab(ZonePosition::Main, tab.clone()).unwrap();
    let panel = model
        .find_tab(&PanelTab::tool(crate::ids::VIEW_FILES))
        .unwrap();
    let target = PanelDrop::Edge {
        panel,
        edge: PanelEdge::Right,
    };
    let before = model.capture();
    let now = Instant::now();
    let (preview, preview_id) = model
        .preview_drop(&source, &tab, &target, (400.0, 400.0), now)
        .unwrap();
    assert_eq!(model.capture(), before);
    let committed_id = model
        .drop_tab(&source, &tab, &target, (400.0, 400.0), now)
        .unwrap();
    assert_eq!(preview_id, committed_id);
    assert_eq!(preview.capture(), model.capture());
}

#[test]
fn explicit_resize_closes_only_the_shrunk_panel_and_retains_tabs() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool("resize");
    let source = model.open_tab(ZonePosition::Left, tab.clone()).unwrap();
    let new = model
        .drop_tab(
            &source,
            &tab,
            &PanelDrop::Edge {
                panel: source.clone(),
                edge: PanelEdge::Right,
            },
            (400.0, 300.0),
            Instant::now(),
        )
        .unwrap();
    let before = model.capture();
    assert!(
        model
            .resize_panel_boundary(ZonePosition::Left, &[], 0, 1, 0.0, 0.0)
            .is_err()
    );
    assert_eq!(model.capture(), before);
    assert_eq!(
        model.resize_panel_boundary(ZonePosition::Left, &[], 0, 1, 185.0, 400.0),
        Ok(Some(new.clone()))
    );
    assert!(!model.panel(&new).unwrap().open);
    assert_eq!(model.find_tab(&tab), Some(new));
    assert!(model.panel(&source).unwrap().open);
    assert!(model.valid());
}

#[test]
fn repeated_boundary_additions_rebalance_and_remain_resizable() {
    let mut model = DockLayout::default();
    let first = model
        .open_tab(ZonePosition::Left, PanelTab::tool("one"))
        .unwrap();
    for index in 2..=3 {
        let tab = PanelTab::tool(format!("item-{index}"));
        model.open_tab(ZonePosition::Left, tab.clone()).unwrap();
        let growth = model.growth_panel(ZonePosition::Left).unwrap();
        model
            .drop_tab(
                &first,
                &tab,
                &PanelDrop::Edge {
                    panel: growth,
                    edge: PanelEdge::Right,
                },
                (1000.0, 600.0),
                Instant::now(),
            )
            .unwrap();
        let sizes = model
            .zone(ZonePosition::Left)
            .allocations((1000.0, 600.0), 8.0)
            .unwrap();
        assert_eq!(sizes.len(), index);
        let widths = sizes.values().map(|size| size.0).collect::<Vec<_>>();
        assert!(widths.iter().all(|width| (*width - widths[0]).abs() < 0.01));
        assert!(model.valid());
    }
    let before = model.capture();
    assert_eq!(
        model.resize_panel_boundary(ZonePosition::Left, &[], 0, 1, 20.0, 984.0),
        Ok(None)
    );
    assert_ne!(model.capture(), before);
    assert!(!model.can_add_panel(ZonePosition::Left));
    assert!(model.valid());
}

#[test]
fn stale_source_and_wrong_zone_edges_leave_the_layout_unchanged() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool(crate::ids::VIEW_FILES);
    let source = model.find_tab(&tab).unwrap();
    let before = model.capture();
    assert!(
        model
            .drop_tab(
                &PanelId::new(999),
                &tab,
                &PanelDrop::Into(source.clone()),
                (400.0, 400.0),
                Instant::now()
            )
            .is_err()
    );
    assert!(
        model
            .drop_tab(
                &source,
                &tab,
                &PanelDrop::Edge {
                    panel: source.clone(),
                    edge: PanelEdge::Left
                },
                (400.0, 400.0),
                Instant::now()
            )
            .is_err()
    );
    assert_eq!(model.capture(), before);
}
