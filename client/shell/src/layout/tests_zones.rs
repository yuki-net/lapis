use super::*;

#[test]
fn main_is_permanent_and_never_accepts_another_panel() {
    let mut layout = DockLayout::default();
    let main = layout.first_panel_in_zone(ZonePosition::Main).unwrap();
    assert!(layout.panel(&main).unwrap().tabs.is_empty());
    layout.set_zone_open(ZonePosition::Main, false);
    assert!(layout.zone_open(ZonePosition::Main));
    assert!(!layout.set_panel_open(&main, false));
    let tab = PanelTab::tool("main-document");
    layout.open_tab(ZonePosition::Main, tab.clone()).unwrap();
    let before = layout.capture();
    for edge in [PanelEdge::Left, PanelEdge::Right, PanelEdge::Top] {
        assert!(
            layout
                .drop_tab(
                    &main,
                    &tab,
                    &PanelDrop::Edge {
                        panel: main.clone(),
                        edge
                    },
                    (1000.0, 700.0),
                    Instant::now()
                )
                .is_err()
        );
        assert_eq!(layout.capture(), before);
    }
    assert!(layout.remove_tab(&main, &tab, Instant::now()));
    assert_eq!(layout.first_panel_in_zone(ZonePosition::Main), Some(main));
    assert!(layout.valid());
}

#[test]
fn side_zones_extend_only_from_the_growth_end_up_to_three_panels() {
    for (position, edge, before) in [
        (ZonePosition::Left, PanelEdge::Right, false),
        (ZonePosition::Right, PanelEdge::Left, true),
        (ZonePosition::Bottom, PanelEdge::Top, true),
    ] {
        let mut layout = DockLayout::default();
        let first = layout.open_tab(position, PanelTab::tool("first")).unwrap();
        for index in 2..=3 {
            let tab = PanelTab::tool(format!("item-{index}"));
            let source = layout.open_tab(position, tab.clone()).unwrap();
            let target = layout.growth_panel(position).unwrap();
            let new = layout
                .drop_tab(
                    &source,
                    &tab,
                    &PanelDrop::Edge {
                        panel: target,
                        edge,
                    },
                    (1000.0, 1000.0),
                    Instant::now(),
                )
                .unwrap();
            let mut order = Vec::new();
            layout
                .zone(position)
                .layout
                .as_ref()
                .unwrap()
                .panels(&mut order);
            assert_eq!(
                if before { order.first() } else { order.last() },
                Some(&new)
            );
            assert_eq!(order.len(), index);
        }
        assert!(!layout.can_add_panel(position));
        let tab = PanelTab::tool("fourth");
        let source = layout.open_tab(position, tab.clone()).unwrap();
        let target = layout.growth_panel(position).unwrap();
        let snapshot = layout.capture();
        assert!(
            layout
                .drop_tab(
                    &source,
                    &tab,
                    &PanelDrop::Edge {
                        panel: target,
                        edge
                    },
                    (1000.0, 1000.0),
                    Instant::now()
                )
                .is_err()
        );
        assert_eq!(layout.capture(), snapshot);
        assert!(
            layout
                .drop_tab(
                    &source,
                    &tab,
                    &PanelDrop::Into(first),
                    (1000.0, 1000.0),
                    Instant::now()
                )
                .is_ok()
        );
        assert!(layout.valid());
    }
}

#[test]
fn split_needs_another_tab_and_a_side_zone_with_a_free_slot() {
    for (position, edge) in [
        (ZonePosition::Left, PanelEdge::Right),
        (ZonePosition::Right, PanelEdge::Left),
        (ZonePosition::Bottom, PanelEdge::Top),
    ] {
        let mut layout = DockLayout::default();
        let first = layout
            .first_panel_in_zone(position)
            .unwrap_or_else(|| layout.open_tab(position, PanelTab::tool("first")).unwrap());
        let first_tab = layout.panel(&first).unwrap().tabs[0].clone();
        assert_eq!(layout.split_edge(position), Some(edge));
        assert!(!layout.can_split_tab(&first, &first_tab));

        let second = PanelTab::tool("second");
        layout.open_tab(position, second.clone()).unwrap();
        assert!(layout.can_split_tab(&first, &first_tab));
        let new_panel = layout
            .drop_tab(
                &first,
                &first_tab,
                &PanelDrop::Edge {
                    panel: layout.growth_panel(position).unwrap(),
                    edge,
                },
                (900.0, 600.0),
                Instant::now(),
            )
            .unwrap();
        assert_eq!(layout.zone_for_panel(&new_panel), Some(position));
        assert!(layout.panel(&first).unwrap().contains(&second));
        assert!(!layout.can_split_tab(&first, &first_tab));
        // 追加先は成長端だけなので、成長端でないPanelのTabは分割できない。
        assert!(!layout.can_split_tab(&first, &second));
        assert!(layout.valid());
    }

    let layout = DockLayout::default();
    let main = layout.first_panel_in_zone(ZonePosition::Main).unwrap();
    assert_eq!(layout.split_edge(ZonePosition::Main), None);
    assert!(!layout.can_split_tab(&main, &PanelTab::tool("main")));
}

#[test]
fn empty_side_zone_can_reopen_and_remains_open_after_restore() {
    let mut layout = DockLayout::default();
    let source = layout.first_panel_in_zone(ZonePosition::Left).unwrap();
    let tab = PanelTab::tool(crate::ids::VIEW_FILES);
    let now = Instant::now();
    assert!(layout.remove_tab(&source, &tab, now));
    layout.finish_due_closes(now + super::super::panel_transition::PANEL_ANIMATION_DURATION);
    assert!(!layout.zone_has_panels(ZonePosition::Left));
    layout.set_zone_open(ZonePosition::Left, true);
    assert!(layout.zone_open(ZonePosition::Left));
    let restored = DockLayout::restore(&layout.capture(), |_| None).unwrap();
    assert!(restored.zone_open(ZonePosition::Left));
    assert!(!restored.zone_has_panels(ZonePosition::Left));
    assert!(restored.valid());
}

#[test]
fn hidden_target_is_rejected_without_changing_the_layout() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool("source");
    let source = model.open_tab(ZonePosition::Main, tab.clone()).unwrap();
    let target = model
        .find_tab(&PanelTab::tool(crate::ids::VIEW_FILES))
        .unwrap();
    model.zones.get_mut(&ZonePosition::Left).unwrap().open = false;
    let before = model.capture();
    assert!(
        model
            .drop_tab(
                &source,
                &tab,
                &PanelDrop::Into(target),
                (400.0, 400.0),
                Instant::now()
            )
            .is_err()
    );
    assert_eq!(model.capture(), before);
}

#[test]
fn zone_and_panel_visibility_restore_independently() {
    let mut model = DockLayout {
        bottom_span_left: true,
        bottom_span_right: true,
        ..DockLayout::default()
    };
    let first_tab = PanelTab::tool("one");
    let second_tab = PanelTab::tool("two");
    let source = model
        .open_tab(ZonePosition::Right, first_tab.clone())
        .unwrap();
    model
        .open_tab(ZonePosition::Right, second_tab.clone())
        .unwrap();
    let second = model
        .drop_tab(
            &source,
            &second_tab,
            &PanelDrop::Edge {
                panel: source.clone(),
                edge: PanelEdge::Left,
            },
            (400.0, 400.0),
            Instant::now(),
        )
        .unwrap();
    model.panel_mut(&second).unwrap().set_open_immediate(false);
    model.zones.get_mut(&ZonePosition::Right).unwrap().open = false;
    let saved = model.capture();
    let tabs = model
        .zones
        .values()
        .flat_map(|zone| zone.panels.values())
        .flat_map(|panel| panel.tabs.clone())
        .collect::<Vec<_>>();
    let restored = DockLayout::restore(&saved, |raw| {
        tabs.iter()
            .find(|tab| &super::super::layout::serialize_tab(tab) == raw)
            .cloned()
    })
    .unwrap();
    assert!(restored.bottom_span_left && restored.bottom_span_right);
    assert!(!restored.zone(ZonePosition::Right).open);
    assert!(restored.panel(&source).unwrap().open);
    assert!(!restored.panel(&second).unwrap().open);
    assert_eq!(restored.find_tab(&first_tab), Some(source));
    assert_eq!(restored.find_tab(&second_tab), Some(second));
}
