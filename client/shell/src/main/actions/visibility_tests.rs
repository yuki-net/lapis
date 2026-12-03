use super::super::*;
struct Empty;
impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn notification_open_reuses_and_activates_the_right_zone_tab(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        Shell::new(
            document.into(),
            HashMap::new(),
            crate::test_support::registry(),
            cx,
        )
    });
    window
        .update(cx, |shell, window, cx| {
            let tab = PanelTab::tool(id::VIEW_NOTIFICATIONS);
            assert!(shell.shell.layout.find_tab(&tab).is_none());
            shell.focus_view_in_zone(
                ZonePosition::Right,
                id::VIEW_NOTIFICATIONS.into(),
                window,
                cx,
            );
            let panel = shell.shell.layout.find_tab(&tab).unwrap();
            assert_eq!(
                shell.shell.layout.zone_for_panel(&panel),
                Some(ZonePosition::Right)
            );
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Right, PanelTab::tool("other"))
                .unwrap();
            shell.focus_view_in_zone(
                ZonePosition::Right,
                id::VIEW_NOTIFICATIONS.into(),
                window,
                cx,
            );
            assert_eq!(shell.shell.focused_panel, Some(panel.clone()));
            assert_eq!(
                shell.shell.layout.panel(&panel).unwrap().active,
                Some(tab.clone())
            );
            assert_eq!(
                shell
                    .shell
                    .layout
                    .placements()
                    .iter()
                    .filter(|(candidate, _)| candidate == &tab)
                    .count(),
                1
            );
            assert!(
                shell
                    .picker_contributions(&PickerTarget::Zone(ZonePosition::Right))
                    .iter()
                    .all(|item| item
                        .view
                        .as_ref()
                        .is_none_or(|view| view.as_str() != id::VIEW_NOTIFICATIONS))
            );
        })
        .unwrap();
}

#[cfg(debug_assertions)]
#[gpui::test]
fn header_notification_button_opens_and_reuses_tab(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let (shell, visual) = cx.add_window_view(|_, cx| {
        let document = cx.new(|_| Empty);
        Shell::new(
            document.into(),
            HashMap::new(),
            crate::test_support::registry(),
            cx,
        )
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    let button = visual.debug_bounds("header-notifications").unwrap();
    let search = visual.debug_bounds("header-search").unwrap();
    let footer = visual.debug_bounds("footer").unwrap();
    assert!(button.origin.x >= search.right());
    assert!(button.bottom() <= footer.origin.y);
    for _ in 0..2 {
        visual.simulate_click(button.center(), gpui::Modifiers::none());
    }
    shell.read_with(visual, |shell, _| {
        let tab = PanelTab::tool(id::VIEW_NOTIFICATIONS);
        let panel = shell.shell.layout.find_tab(&tab).unwrap();
        assert_eq!(
            shell.shell.layout.zone_for_panel(&panel),
            Some(ZonePosition::Right)
        );
        assert_eq!(
            shell
                .shell
                .layout
                .placements()
                .iter()
                .filter(|(candidate, _)| candidate == &tab)
                .count(),
            1
        );
    });
}

#[gpui::test]
fn empty_side_zones_reopen_by_command_without_opening_picker(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        Shell::new(
            document.into(),
            HashMap::new(),
            crate::test_support::registry(),
            cx,
        )
    });
    window
        .update(cx, |shell, window, cx| {
            for position in [
                ZonePosition::Left,
                ZonePosition::Right,
                ZonePosition::Bottom,
            ] {
                let tab = PanelTab::tool(format!("fixture-{position:?}"));
                let id = shell.shell.layout.open_tab(position, tab.clone()).unwrap();
                let tabs = shell.shell.layout.panel(&id).unwrap().tabs.clone();
                let now = client_ui_kit::time::Instant::now();
                for tab in tabs {
                    assert!(shell.shell.layout.remove_tab(&id, &tab, now));
                }
                shell
                    .shell
                    .layout
                    .finish_due_closes(now + crate::panel_transition::PANEL_ANIMATION_DURATION);
                assert!(!shell.shell.layout.zone_has_panels(position));
                assert!(!shell.shell.layout.zone_open(position));
                shell.execute_toggle_zone(position, window, cx);
                assert!(shell.shell.layout.zone_open(position));
                assert!(shell.shell.tool_picker.is_none());
                let first = shell
                    .shell
                    .layout
                    .open_tab(position, PanelTab::tool("one"))
                    .unwrap();
                let edge = match position {
                    ZonePosition::Left => PanelEdge::Right,
                    ZonePosition::Right => PanelEdge::Left,
                    ZonePosition::Bottom => PanelEdge::Top,
                    ZonePosition::Main => unreachable!(),
                };
                for count in 1..=3 {
                    let geometry = crate::dock_geometry::DockGeometry::single_zone(
                        &shell.shell.layout,
                        position,
                        (900.0, 600.0),
                    );
                    let growth = shell.shell.layout.growth_panel(position).unwrap();
                    let rect = geometry.panels[&growth];
                    let point = match edge {
                        PanelEdge::Right => (rect.x + rect.width - 1.0, rect.y + rect.height / 2.0),
                        PanelEdge::Left => (rect.x + 1.0, rect.y + rect.height / 2.0),
                        PanelEdge::Top => (rect.x + rect.width / 2.0, rect.y + 1.0),
                    };
                    let target = crate::dock_geometry::DockGeometry::drop_target(
                        &shell.shell.layout,
                        geometry.panels.iter().map(|(id, rect)| (id.clone(), *rect)),
                        geometry.zones.iter().map(|(zone, rect)| (*zone, *rect)),
                        point,
                    )
                    .unwrap();
                    if count == 3 {
                        assert_eq!(target, PanelDrop::Into(growth));
                    } else {
                        assert_eq!(
                            target,
                            PanelDrop::Edge {
                                panel: growth,
                                edge
                            }
                        );
                        let tab = PanelTab::tool(format!("extra-{count}"));
                        let source = shell.shell.layout.open_tab(position, tab.clone()).unwrap();
                        shell
                            .shell
                            .layout
                            .drop_tab(&source, &tab, &target, (900.0, 600.0), now)
                            .unwrap();
                    }
                    assert_eq!(
                        shell
                            .shell
                            .layout
                            .panel_ids()
                            .iter()
                            .filter(|id| shell.shell.layout.zone_for_panel(id) == Some(position))
                            .count(),
                        count + usize::from(count < 3)
                    );
                }
                assert!(shell.shell.layout.panel(&first).is_some());
                for (tab, id) in shell.shell.layout.placements() {
                    if shell.shell.layout.zone_for_panel(&id) == Some(position) {
                        assert!(shell.shell.layout.remove_tab(&id, &tab, now));
                    }
                }
                shell
                    .shell
                    .layout
                    .finish_due_closes(now + crate::panel_transition::PANEL_ANIMATION_DURATION);
                assert!(!shell.shell.layout.zone_has_panels(position));
                shell.execute_toggle_zone(position, window, cx);
                assert!(shell.shell.layout.zone_open(position));
                assert!(shell.shell.tool_picker.is_none());
                shell.execute_toggle_zone(position, window, cx);
            }
            assert!(shell.shell.layout.zone_open(ZonePosition::Main));
            assert_eq!(
                shell
                    .shell
                    .layout
                    .panel_ids()
                    .iter()
                    .filter(|id| shell.shell.layout.zone_for_panel(id) == Some(ZonePosition::Main))
                    .count(),
                1
            );
        })
        .unwrap();
}

#[gpui::test]
fn header_zone_and_view_menu_keep_individual_panels_recoverable(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let document = cx.new(|_| Empty);
        let shell = cx.new(|cx| {
            Shell::new(
                document.into(),
                HashMap::new(),
                crate::test_support::registry(),
                cx,
            )
        });
        shell.update(cx, |shell, cx| {
            let a = shell
                .shell
                .layout
                .first_panel_in_zone(ZonePosition::Left)
                .unwrap();
            let tab = PanelTab::tool_instance("terminal", "visible-terminal");
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Left, tab.clone())
                .unwrap();
            let b = shell
                .shell
                .layout
                .drop_tab(
                    &a,
                    &tab,
                    &PanelDrop::Edge {
                        panel: a.clone(),
                        edge: PanelEdge::Right,
                    },
                    (600.0, 400.0),
                    client_ui_kit::time::Instant::now(),
                )
                .unwrap();
            let placements = shell.shell.layout.placements();
            shell.shell.focused_panel = Some(b.clone());
            shell.toggle_panel_visibility(b.clone(), cx);
            assert_ne!(shell.shell.focused_panel, Some(b.clone()));
            shell.toggle_zone(ZonePosition::Left, cx);
            assert!(!shell.shell.layout.zone_open(ZonePosition::Left));
            shell.toggle_zone(ZonePosition::Left, cx);
            assert!(shell.shell.layout.panel(&a).unwrap().requested_open());
            assert!(!shell.shell.layout.panel(&b).unwrap().requested_open());
            shell.toggle_panel_visibility(a.clone(), cx);
            assert!(!shell.shell.layout.zone_open(ZonePosition::Left));
            let entries = shell.panel_visibility_entries();
            assert!(entries.iter().any(|(id, _, open)| id == &a && !open));
            assert!(entries.iter().any(|(id, _, open)| id == &b && !open));
            shell.toggle_panel_visibility(b.clone(), cx);
            assert!(shell.shell.layout.panel(&b).unwrap().requested_open());
            assert!(!shell.shell.layout.panel(&a).unwrap().requested_open());
            assert_eq!(shell.shell.layout.placements(), placements);
            assert!(shell.shell.layout.valid());
        });
    });
}
