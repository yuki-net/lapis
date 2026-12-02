use super::*;

#[test]
fn tab_reordering_keeps_pinned_tabs_on_the_left() {
    let mut layout = DockLayout::default();
    let one = PanelTab::tool("one");
    let two = PanelTab::tool("two");
    let three = PanelTab::tool("three");
    let panel = layout.open_tab(ZonePosition::Main, one.clone()).unwrap();
    layout.open_tab(ZonePosition::Main, two.clone()).unwrap();
    layout.open_tab(ZonePosition::Main, three.clone()).unwrap();
    layout.set_tab_pinned(&one, true);
    layout.set_tab_pinned(&two, true);
    assert!(layout.reorder_tabs(&panel, &two, &one, false));
    assert_eq!(
        layout.panel(&panel).unwrap().tabs,
        vec![two.clone(), one.clone(), three.clone()]
    );
    assert!(layout.reorder_tabs(&panel, &three, &two, false));
    assert_eq!(layout.panel(&panel).unwrap().tabs, vec![two, one, three]);
}

#[test]
fn pinned_tabs_sort_first_survive_restore_and_panel_moves() {
    let mut layout = DockLayout::default();
    let first = PanelTab::tool("pin-test-first");
    let pinned = PanelTab::tool("pin-test-pinned");
    let source = layout.open_tab(ZonePosition::Main, first.clone()).unwrap();
    layout.open_tab(ZonePosition::Main, pinned.clone()).unwrap();
    assert!(layout.set_tab_pinned(&pinned, true));
    assert_eq!(
        layout.panel(&source).unwrap().tabs,
        vec![pinned.clone(), first.clone()]
    );
    let saved = layout.capture();
    let all = [
        first.clone(),
        pinned.clone(),
        PanelTab::tool(crate::ids::VIEW_FILES),
    ];
    let mut restored = DockLayout::restore(&saved, |raw| {
        all.iter().find(|tab| &serialize_tab(tab) == raw).cloned()
    })
    .unwrap();
    assert!(restored.tab_is_pinned(&pinned));
    let source = restored.find_tab(&pinned).unwrap();
    let target = restored
        .open_tab(ZonePosition::Right, PanelTab::tool("target"))
        .unwrap();
    restored
        .drop_tab(
            &source,
            &pinned,
            &PanelDrop::Into(target.clone()),
            (1000., 700.),
            Instant::now(),
        )
        .unwrap();
    assert!(restored.tab_is_pinned(&pinned));
    assert_eq!(restored.panel(&target).unwrap().tabs.first(), Some(&pinned));
    assert!(restored.set_tab_pinned(&pinned, false));
    assert!(!restored.tab_is_pinned(&pinned));
}

#[test]
fn tab_move_closes_empty_source_without_creating_panel() {
    let mut model = DockLayout::default();
    let main_tab = PanelTab::tool("main");
    let main = model
        .open_tab(ZonePosition::Main, main_tab.clone())
        .unwrap();
    let left = model
        .find_tab(&PanelTab::tool(crate::ids::VIEW_FILES))
        .unwrap();
    let before = model
        .zones
        .values()
        .map(|zone| zone.panels.len())
        .sum::<usize>();
    model
        .drop_tab(
            &main,
            &main_tab,
            &PanelDrop::Into(left.clone()),
            (800.0, 600.0),
            Instant::now(),
        )
        .unwrap();
    assert_eq!(
        model
            .zones
            .values()
            .map(|zone| zone.panels.len())
            .sum::<usize>(),
        before
    );
    assert!(!model.finish_empty_close(&main));
    assert_eq!(
        model
            .zones
            .values()
            .map(|zone| zone.panels.len())
            .sum::<usize>(),
        before
    );
    assert_eq!(model.find_tab(&main_tab), Some(left));
    assert!(model.valid());
}

#[test]
fn empty_main_panel_accepts_a_tab_and_remains_after_removal() {
    let mut model = DockLayout::default();
    let main = model.first_panel_in_zone(ZonePosition::Main).unwrap();
    assert!(model.panel(&main).unwrap().tabs.is_empty());
    let tab = PanelTab::tool(crate::ids::VIEW_FILES);
    let source = model.find_tab(&tab).unwrap();
    let now = Instant::now();
    let target = model
        .drop_tab(
            &source,
            &tab,
            &PanelDrop::Into(main.clone()),
            (0.0, 0.0),
            now,
        )
        .unwrap();
    assert_eq!(model.find_tab(&tab), Some(target));
    assert!(model.zone_has_panels(ZonePosition::Main));
    assert!(model.remove_tab(&main, &tab, now));
    assert_eq!(model.first_panel_in_zone(ZonePosition::Main), Some(main));
    model.finish_due_closes(now + super::super::panel_transition::PANEL_ANIMATION_DURATION);
    assert!(!model.zone_has_panels(ZonePosition::Left));
    assert!(!model.zone_open(ZonePosition::Left));
}

#[test]
fn duplicate_view_instance_is_rejected_without_changing_any_zone() {
    let mut model = DockLayout::default();
    let original = PanelTab::tool_instance("one", "shared-instance");
    let duplicate = PanelTab::tool_instance("two", "shared-instance");
    model.open_tab(ZonePosition::Main, original).unwrap();
    let before = model.capture();
    assert!(model.open_tab(ZonePosition::Right, duplicate).is_err());
    assert_eq!(model.capture(), before);
}

#[test]
fn two_terminal_tabs_stay_independent_until_they_reference_the_same_session() {
    let mut layout = DockLayout::default();
    // 開くたびに別の個体。1つ目と2つ目が同じタブとして畳まれない。
    let first = PanelTab::external(crate::ids::VIEW_TERMINAL, "terminal:one", None);
    let second = PanelTab::external(crate::ids::VIEW_TERMINAL, "terminal:two", None);
    let panel = layout
        .open_tab(ZonePosition::Bottom, first.clone())
        .unwrap();
    layout
        .open_tab(ZonePosition::Bottom, second.clone())
        .unwrap();
    assert_eq!(layout.panel(&panel).unwrap().tabs.len(), 2);
    assert_ne!(first.instance_id(), second.instance_id());

    // 起動で Resource が決まっても、タブの個体は保たれる。
    let bound = first.with_resource(Some("terminal-a".to_owned()));
    assert_eq!(bound.instance_id(), first.instance_id());
    assert_eq!(bound.resource(), Some("terminal-a"));
    assert!(layout.rebind_tab(&first, bound.clone()));
    assert_eq!(layout.find_tab(&bound), Some(panel.clone()));
    // 別のセッションを参照するタブを開いても、既存タブは畳まれない。
    let other = PanelTab::external(
        crate::ids::VIEW_TERMINAL,
        "terminal:b",
        Some("terminal-b".to_owned()),
    );
    layout
        .open_tab(ZonePosition::Bottom, other.clone())
        .unwrap();
    assert_eq!(layout.panel(&panel).unwrap().tabs.len(), 3);
    assert_eq!(layout.find_tab(&bound), Some(panel.clone()));
}

#[test]
fn rebinding_a_terminal_tab_keeps_pin_and_active_selection() {
    let mut layout = DockLayout::default();
    let first = PanelTab::external(crate::ids::VIEW_TERMINAL, "terminal:one", None);
    let other = PanelTab::tool(crate::ids::VIEW_FILES);
    let panel = layout
        .open_tab(ZonePosition::Bottom, first.clone())
        .unwrap();
    layout
        .open_tab(ZonePosition::Bottom, other.clone())
        .unwrap();
    assert!(layout.set_tab_pinned(&first, true));
    layout.activate_existing_tab(&first);

    let bound = first.with_resource(Some("terminal-a".to_owned()));
    assert!(layout.rebind_tab(&first, bound.clone()));
    assert!(layout.tab_is_pinned(&bound));
    assert_eq!(layout.panel(&panel).unwrap().active, Some(bound.clone()));
    assert!(layout.find_tab(&first).is_none());
    assert!(layout.valid());
}

#[test]
fn opening_an_existing_tab_reopens_its_zone() {
    let mut model = DockLayout::default();
    let tab = PanelTab::tool("saved");
    let id = model.open_tab(ZonePosition::Right, tab.clone()).unwrap();
    model
        .zones
        .get_mut(&ZonePosition::Right)
        .unwrap()
        .set_open(false);
    assert!(!model.zone(ZonePosition::Right).open);
    assert_eq!(model.open_tab(ZonePosition::Right, tab), Ok(id));
    assert!(model.zone(ZonePosition::Right).open);
}

#[test]
fn moving_a_tab_into_a_closed_zone_reopens_its_existing_panel() {
    let mut model = DockLayout::default();
    let incoming = PanelTab::tool("incoming");
    let source = model
        .open_tab(ZonePosition::Main, incoming.clone())
        .unwrap();
    let target = model
        .open_tab(ZonePosition::Right, PanelTab::tool("kept"))
        .unwrap();
    assert!(model.set_panel_open(&target, false));
    let actual = model
        .move_tab_to_zone(ZonePosition::Right, incoming.clone(), Instant::now())
        .unwrap();
    assert_eq!(actual, target);
    assert!(model.zone_open(ZonePosition::Right));
    assert!(model.panel(&target).unwrap().contains(&incoming));
    assert!(model.panel(&source).unwrap().tabs.is_empty());
    assert!(model.valid());
}
