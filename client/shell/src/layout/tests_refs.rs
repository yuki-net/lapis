use super::*;

#[test]
fn references_match_the_view_as_well_as_the_resource_or_instance() {
    let first = PanelTab::external("example.first", "opaque", Some("same-resource".into()));
    let other = PanelTab::external("example.other", "other", Some("same-resource".into()));
    assert!(tab_refers_to(&serialize_tab(&first), &first));
    assert!(!tab_refers_to(&serialize_tab(&first), &other));
    let first = first.with_resource(None);
    let other = PanelTab::tool_instance("example.other", "opaque");
    assert!(!tab_refers_to(&serialize_tab(&first), &other));
}

#[test]
fn saved_zone_names_are_the_current_zone_contract() {
    let saved = DockLayout::default().capture();
    assert_eq!(saved.version, 3);
    let mut names = saved
        .zones
        .iter()
        .map(|zone| zone.position.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["bottom", "left", "main", "right"]);
    let json = serde_json::to_string(&saved).unwrap();
    let decoded = serde_json::from_str(&json).unwrap();
    assert!(DockLayout::restore(&decoded, |_| None).is_some());
    let mut obsolete = saved;
    obsolete.zones[0].position.push_str("-panel");
    assert!(DockLayout::restore(&obsolete, |_| None).is_none());
}

#[test]
fn resource_tab_persists_the_host_id_and_restores_the_same_resource() {
    let mut layout = DockLayout::default();
    let tab = PanelTab::external(
        crate::ids::VIEW_TERMINAL,
        "terminal:host-terminal",
        Some("host-terminal".to_owned()),
    );
    layout.open_tab(ZonePosition::Bottom, tab.clone()).unwrap();
    let saved = layout.capture();
    assert!(
        saved
            .zones
            .iter()
            .flat_map(|zone| &zone.panels)
            .flat_map(|panel| &panel.tabs)
            .any(|reference| matches!(
                reference,
                client_state::TabRef::Resource { id, .. } if id == "host-terminal"
            ))
    );
    let tabs = layout
        .placements()
        .into_iter()
        .map(|(tab, _)| tab)
        .collect::<Vec<_>>();
    let restored = DockLayout::restore(&saved, |reference| {
        tabs.iter()
            .find(|tab| &serialize_tab(tab) == reference)
            .cloned()
    })
    .unwrap();
    assert!(restored.find_tab(&tab).is_some());
    assert_eq!(restored.capture(), saved);
}

#[test]
fn unstarted_terminal_tab_is_not_persisted_as_a_host_session() {
    let mut layout = DockLayout::default();
    let unstarted = PanelTab::external(crate::ids::VIEW_TERMINAL, "terminal:one", None);
    layout
        .open_tab(ZonePosition::Bottom, unstarted.clone())
        .unwrap();
    let saved = serialize_tab(&unstarted);
    // Resource 未確定のタブは View 参照として保存し、存在しない PTY を指さない。
    assert!(matches!(saved, client_state::TabRef::View { .. }));
    let started = unstarted.with_resource(Some("terminal-a".to_owned()));
    assert!(matches!(
        serialize_tab(&started),
        client_state::TabRef::Resource { .. }
    ));
}

#[test]
fn legacy_terminal_pin_moves_to_the_restored_resource_tab() {
    let mut zone = Zone::new(ZonePosition::Bottom);
    let id = PanelId::new(1);
    let tab = PanelTab::external(
        crate::ids::VIEW_TERMINAL,
        "terminal:host-terminal",
        Some("host-terminal".to_owned()),
    );
    assert!(zone.add_panel(id.clone(), vec![tab.clone()], None));
    let saved = zone.capture();
    // 旧形式の保存値: View を指定しない terminal 参照。
    let mut legacy = saved.clone();
    legacy.panels[0].pinned_tabs = vec![client_state::TabRef::Resource {
        view: None,
        id: "host-terminal".into(),
    }];
    let mut parse = |raw: &client_state::TabRef| match raw {
        client_state::TabRef::Resource { id, .. } if id == "host-terminal" => Some(tab.clone()),
        _ => None,
    };
    let restored = Zone::restore(&legacy, &mut parse).unwrap();
    assert!(restored.panels[&id].pinned.contains(&tab));
}

#[test]
fn restore_rejects_duplicate_zone_and_wrong_version() {
    let model = DockLayout::default();
    let mut saved = model.capture();
    saved.version = 1;
    assert!(DockLayout::restore(&saved, |_| None).is_none());
    saved.version = 3;
    saved.zones.push(saved.zones[0].clone());
    assert!(DockLayout::restore(&saved, |_| None).is_none());
}

#[test]
fn restore_rejects_invalid_sizes_and_missing_zones() {
    let model = DockLayout::default();
    let mut saved = model.capture();
    saved.zones[0].extent_ratio = f32::NAN;
    assert!(DockLayout::restore(&saved, |_| None).is_none());
    let mut saved = model.capture();
    saved.zones.pop();
    assert!(DockLayout::restore(&saved, |_| None).is_none());
}

#[test]
fn restore_rejects_panel_tree_mismatch() {
    let model = DockLayout::default();
    let mut saved = model.capture();
    let zone = saved
        .zones
        .iter_mut()
        .find(|zone| zone.position == "left")
        .unwrap();
    zone.panels[0].id = "panel-999".into();
    assert!(
            DockLayout::restore(&saved, |raw| {
                matches!(raw, client_state::TabRef::View { id, .. } if id.contains(crate::ids::VIEW_FILES))
                    .then(|| PanelTab::tool(crate::ids::VIEW_FILES))
            })
            .is_none()
        );
}

#[test]
fn restore_rejects_duplicate_tabs_across_zones() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool("same");
    model.open_tab(ZonePosition::Main, tab.clone()).unwrap();
    model
        .open_tab(ZonePosition::Right, PanelTab::tool("right"))
        .unwrap();
    let mut saved = model.capture();
    let raw = super::serialize_tab(&tab);
    let right = saved
        .zones
        .iter_mut()
        .find(|zone| zone.position == "right")
        .unwrap();
    right.panels[0].tabs = vec![raw.clone()];
    right.panels[0].active_tab = Some(raw);
    assert!(
        DockLayout::restore(&saved, |raw| {
            if matches!(
                raw,
                client_state::TabRef::View { id, .. } if id.contains("shared:same")
            ) {
                Some(tab.clone())
            } else {
                Some(PanelTab::tool(crate::ids::VIEW_FILES))
            }
        })
        .is_none()
    );
}
