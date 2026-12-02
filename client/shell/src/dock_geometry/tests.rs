use super::*;

#[test]
fn window_shrink_preserves_ratios_and_does_not_mutate_layout() {
    let mut layout = DockLayout::default();
    layout.set_zone_open(ZonePosition::Right, true);
    layout.set_zone_open(ZonePosition::Bottom, true);
    let saved = layout.capture();
    let now = Instant::now() + std::time::Duration::from_secs(1);
    let geometry = |size| DockGeometry::calculate(&layout, size, false, (false, false), now);
    let large = geometry((1440.0, 900.0));
    let small = geometry((500.0, 300.0));
    let ratio = |g: &DockGeometry, p| {
        g.zones[&p].width
            / (g.zones[&ZonePosition::Left].width
                + g.zones[&ZonePosition::Main].width
                + g.zones[&ZonePosition::Right].width)
    };
    for p in [ZonePosition::Left, ZonePosition::Main, ZonePosition::Right] {
        assert!((ratio(&large, p) - ratio(&small, p)).abs() < 0.0001);
    }
    assert_eq!(geometry((1440.0, 900.0)).zones, large.zones);
    assert_eq!(layout.capture(), saved);
    let tiny = geometry((1.0, 1.0));
    assert!(
        tiny.zones
            .values()
            .all(|r| r.width >= 0.0 && r.height >= 0.0)
    );
}

#[test]
fn all_bars_off_uses_the_full_viewport_without_outer_padding() {
    let mut layout = DockLayout::default();
    layout.set_zone_open(ZonePosition::Left, false);
    let now = Instant::now() + std::time::Duration::from_secs(1);
    let geometry = DockGeometry::calculate_with_chrome(
        &layout,
        (900.0, 600.0),
        false,
        (false, false),
        ChromeMetrics {
            frame_top: 0.0,
            top_height: 0.0,
            footer_height: 0.0,
            padding: 0.0,
        },
        now,
    );
    assert_eq!(
        geometry.frame,
        DockRect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 600.0
        }
    );
    assert_eq!(
        geometry.zones[&ZonePosition::Main],
        DockRect {
            x: 0.0,
            y: 0.0,
            width: 900.0,
            height: 600.0
        }
    );
}

#[test]
fn detached_and_root_share_main_frame_padding() {
    let mut layout = DockLayout::default();
    layout.set_zone_open(ZonePosition::Left, false);
    let now = Instant::now() + std::time::Duration::from_secs(1);
    let root = DockGeometry::calculate(&layout, (900.0, 600.0), false, (false, false), now);
    let detached = DockGeometry::calculate(&layout, (900.0, 600.0), true, (false, false), now);
    assert_eq!(root.frame, detached.frame);
    assert_eq!(
        root.zones[&ZonePosition::Main],
        detached.zones[&ZonePosition::Main]
    );
}

#[test]
fn zone_resize_uses_the_boundary_centre_without_a_size_jump() {
    let layout = DockLayout::default();
    let now = Instant::now() + std::time::Duration::from_secs(1);
    let geometry = DockGeometry::calculate(&layout, (900.0, 600.0), false, (false, false), now);
    let left = geometry.zones[&ZonePosition::Left];
    let (width, _) = geometry
        .zone_resize(
            ZonePosition::Left,
            left.x + left.width + geometry.gap / 2.0,
            left.y,
        )
        .unwrap();
    assert!((width - left.width).abs() < 0.001);
}

#[test]
fn all_zones_expose_only_permitted_panel_add_targets() {
    use super::super::PanelTab;
    for (position, edge) in [
        (ZonePosition::Left, PanelEdge::Right),
        (ZonePosition::Right, PanelEdge::Left),
        (ZonePosition::Bottom, PanelEdge::Top),
    ] {
        let mut layout = DockLayout::default();
        for (tab, id) in layout.placements() {
            if layout.zone_for_panel(&id) == Some(position) {
                assert!(layout.remove_tab(&id, &tab, Instant::now()));
            }
        }
        layout.finish_due_closes(
            Instant::now() + super::super::panel_transition::PANEL_ANIMATION_DURATION,
        );
        assert!(!layout.zone_has_panels(position));
        let first = layout.open_tab(position, PanelTab::tool("first")).unwrap();
        for count in 1..=3 {
            let geometry = DockGeometry::single_zone(&layout, position, (900.0, 600.0));
            let growth = layout.growth_panel(position).unwrap();
            let rect = geometry.panels[&growth];
            let point = match edge {
                PanelEdge::Right => (rect.x + rect.width - 1.0, rect.y + rect.height / 2.0),
                PanelEdge::Left => (rect.x + 1.0, rect.y + rect.height / 2.0),
                PanelEdge::Top => (rect.x + rect.width / 2.0, rect.y + 1.0),
            };
            let target = DockGeometry::drop_target(
                &layout,
                geometry.panels.iter().map(|(id, rect)| (id.clone(), *rect)),
                geometry.zones.iter().map(|(zone, rect)| (*zone, *rect)),
                point,
            );
            if count == 3 {
                assert_eq!(target, Some(PanelDrop::Into(growth)));
            } else {
                assert_eq!(
                    target,
                    Some(PanelDrop::Edge {
                        panel: growth.clone(),
                        edge
                    })
                );
                let tab = PanelTab::tool(format!("extra-{count}"));
                let source = layout.open_tab(position, tab.clone()).unwrap();
                layout
                    .drop_tab(
                        &source,
                        &tab,
                        &PanelDrop::Edge {
                            panel: growth,
                            edge,
                        },
                        (900.0, 600.0),
                        Instant::now(),
                    )
                    .unwrap();
            }
        }
        assert!(layout.panel(&first).is_some());
    }
    let layout = DockLayout::default();
    let main = layout.first_panel_in_zone(ZonePosition::Main).unwrap();
    let geometry = DockGeometry::single_zone(&layout, ZonePosition::Main, (900.0, 600.0));
    let rect = geometry.panels[&main];
    for point in [
        (rect.x + 1.0, rect.y + rect.height / 2.0),
        (rect.x + rect.width - 1.0, rect.y + rect.height / 2.0),
        (rect.x + rect.width / 2.0, rect.y + 1.0),
    ] {
        assert_eq!(
            DockGeometry::drop_target(
                &layout,
                geometry.panels.iter().map(|(id, r)| (id.clone(), *r)),
                geometry.zones.iter().map(|(zone, r)| (*zone, *r)),
                point
            ),
            Some(PanelDrop::Into(main.clone()))
        );
    }
}
