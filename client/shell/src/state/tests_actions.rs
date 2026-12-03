use crate::ids as id;
use client_ui_kit::time::Instant;
use protocol_types::extension_ui::ViewId;

use super::*;

#[test]
fn picker_adds_to_clicked_panel_and_preserves_shared_identity() {
    let mut shell = ShellState::default();
    let left = shell
        .layout
        .first_panel_in_zone(ZonePosition::Left)
        .unwrap();
    let tab = PanelTab::tool(id::VIEW_FILES);
    let other = PanelTab::tool("other");
    shell
        .layout
        .open_tab(ZonePosition::Left, other.clone())
        .unwrap();
    let second = shell
        .layout
        .drop_tab(
            &left,
            &other,
            &crate::PanelDrop::Edge {
                panel: left.clone(),
                edge: crate::PanelEdge::Right,
            },
            (600.0, 400.0),
            Instant::now(),
        )
        .unwrap();
    assert!(shell.open_panel_tab(&second, tab.clone()));
    assert!(!shell.layout.panel(&left).unwrap().contains(&tab));
    assert!(shell.layout.panel(&second).unwrap().contains(&tab));
    assert_eq!(shell.focused_panel, Some(second));
    let before = shell.layout.capture();
    assert!(!shell.open_panel_tab(&PanelId::new(999), tab));
    assert_eq!(shell.layout.capture(), before);
    assert!(shell.layout.valid());
}

#[test]
fn unavailable_view_is_hidden_without_removing_layout_or_task_visibility() {
    let mut shell = ShellState::default();
    let view = protocol_types::extension_ui::ViewId::new("example.view");
    let tab = PanelTab::tool(view.clone());
    shell
        .layout
        .open_tab(ZonePosition::Bottom, tab.clone())
        .unwrap();
    let saved = shell.layout.capture();
    shell.hidden_view_types.insert(view.clone());
    assert!(!shell.view_visible(&tab));
    assert_eq!(shell.layout.capture(), saved);
    shell.hidden_views.insert(tab.instance_id());
    shell.hidden_view_types.remove(&view);
    assert!(!shell.view_visible(&tab));
    shell.hidden_views.remove(&tab.instance_id());
    assert!(shell.view_visible(&tab));
    assert_eq!(shell.layout.capture(), saved);
}

#[test]
fn presentation_refresh_keeps_an_explicit_tool_tab_active() {
    let mut shell = ShellState::default();
    let document = test_document("doc", true);
    let document_tab = PanelTab::Document(document.id.clone());
    let tool = PanelTab::tool(id::VIEW_TERMINAL);
    shell
        .layout
        .open_tab(ZonePosition::Main, document_tab.clone())
        .unwrap();
    shell
        .layout
        .open_tab(ZonePosition::Main, tool.clone())
        .unwrap();
    shell.synchronize_documents(std::slice::from_ref(&document));
    shell.layout.activate_existing_tab(&tool);

    shell.synchronize_documents(std::slice::from_ref(&document));

    let panel = shell.layout.panel_for_tab(&tool).unwrap();
    assert_eq!(
        shell.layout.panel(&panel).unwrap().active.as_ref(),
        Some(&tool)
    );
}

#[test]
fn presentation_refresh_activates_a_new_active_document() {
    let mut shell = ShellState::default();
    let first = test_document("doc", true);
    let tool = PanelTab::tool(id::VIEW_TERMINAL);
    shell
        .layout
        .open_tab(ZonePosition::Main, PanelTab::Document(first.id.clone()))
        .unwrap();
    shell
        .layout
        .open_tab(ZonePosition::Main, tool.clone())
        .unwrap();
    shell.synchronize_documents(std::slice::from_ref(&first));
    shell.layout.activate_existing_tab(&tool);
    let second = test_document("other", true);
    let mut first = first;
    first.active = false;

    shell.synchronize_documents(&[first, second.clone()]);

    let panel = shell
        .layout
        .panel_for_tab(&PanelTab::Document(second.id.clone()))
        .unwrap();
    assert_eq!(
        shell.layout.panel(&panel).unwrap().active.as_ref(),
        Some(&PanelTab::Document(second.id))
    );
}

fn test_document(id: &str, active: bool) -> DocumentTab {
    DocumentTab {
        id: protocol_types::editor_core::DocumentId::new(id),
        display_name: id.to_owned(),
        path: None,
        dirty: false,
        external_change: protocol_types::document::ExternalChange::Unchanged,
        encoding: Default::default(),
        active,
    }
}

#[test]
fn initializes_four_zones_with_one_permanent_main_panel() {
    let state = ShellState::default();
    assert_eq!(state.layout.capture().zones.len(), 4);
    assert!(state.layout.zone_open(ZonePosition::Main));
    assert!(state.layout.zone_open(ZonePosition::Left));
    assert!(!state.layout.zone_open(ZonePosition::Bottom));
    assert!(!state.layout.zone_open(ZonePosition::Right));
    assert_eq!(state.panels().len(), 2);
    let main = state
        .layout
        .first_panel_in_zone(ZonePosition::Main)
        .unwrap();
    assert!(state.layout.panel(&main).unwrap().tabs.is_empty());
    assert!(
        state
            .layout
            .find_tab(&PanelTab::tool(id::VIEW_FILES))
            .is_some()
    );
}

#[test]
fn terminal_tab_presence_distinguishes_hidden_panels_from_closed_tabs() {
    let mut state = ShellState::default();
    let terminal = PanelTab::external(id::VIEW_TERMINAL, "terminal:one", None);
    let panel = state
        .layout
        .open_tab(ZonePosition::Bottom, terminal.clone())
        .unwrap();
    // タブがあるので自動起動の対象になる。
    assert!(state.layout.find_tab(&terminal).is_some());
    assert!(state.terminal_tab_visible());
    // Zone を閉じてもタブは残る。detach 相当で、終了の対象ではない。
    state.layout.set_zone_open(ZonePosition::Bottom, false);
    assert!(state.layout.find_tab(&terminal).is_some());
    assert!(!state.terminal_tab_visible());
    // タブを消したら、セッション終了の対象になる。
    state.layout.remove_tab(&panel, &terminal, Instant::now());
    assert!(state.layout.find_tab(&terminal).is_none());
    assert!(!state.terminal_tab_visible());
}

#[test]
fn terminal_tab_visibility_follows_the_selected_tab_of_each_panel() {
    let mut state = ShellState::default();
    let terminal = PanelTab::external(id::VIEW_TERMINAL, "terminal:visible-test", None);
    let panel = state
        .layout
        .open_tab(ZonePosition::Bottom, terminal.clone())
        .unwrap();
    let other = PanelTab::tool_instance(ViewId::new(id::VIEW_PREVIEW), "preview:visible-test");
    assert!(
        state
            .layout
            .insert_tab_in_panel(&panel, other.clone(), false)
    );

    // 同じパネルでも、選択中のタブが Terminal のときだけ可視とみなす。
    state.layout.activate_existing_tab(&terminal);
    assert!(state.terminal_tab_visible());
    state.layout.activate_existing_tab(&other);
    assert!(
        !state.terminal_tab_visible(),
        "別タブを表示している間は Terminal タブは画面に出ていない"
    );

    // 非表示の Panel に Terminal が選択されていても、可視にはならない。
    state.layout.activate_existing_tab(&terminal);
    state.layout.set_panel_open(&panel, false);
    assert!(!state.terminal_tab_visible());
}

#[test]
fn view_visibility_in_layout_covers_views_that_only_poll_while_shown() {
    let mut state = ShellState::default();
    let resources = PanelTab::tool(id::VIEW_RESOURCES);
    let panel = state
        .layout
        .open_tab(ZonePosition::Bottom, resources.clone())
        .unwrap();
    assert!(state.view_visible_in_layout(id::VIEW_RESOURCES));

    // 同じパネルの別タブを選んでいる間は表示されていない。
    let other = PanelTab::tool(id::VIEW_GIT);
    assert!(
        state
            .layout
            .insert_tab_in_panel(&panel, other.clone(), false)
    );
    state.layout.activate_existing_tab(&other);
    assert!(!state.view_visible_in_layout(id::VIEW_RESOURCES));

    state.layout.activate_existing_tab(&resources);
    assert!(state.view_visible_in_layout(id::VIEW_RESOURCES));

    // Panel を閉じると、選択中でも表示されていない。
    state.layout.set_panel_open(&panel, false);
    assert!(!state.view_visible_in_layout(id::VIEW_RESOURCES));
    // 未登録の View も安全に false になる。
    assert!(!state.view_visible_in_layout("snowfairy.view.unknown"));
}

#[test]
fn generated_tool_instances_are_stable_and_distinct() {
    let mut state = ShellState::default();
    let view = ViewId::new(id::VIEW_TERMINAL);

    let first = state.next_tool_instance(&view).unwrap();
    let second = state.next_tool_instance(&view).unwrap();

    assert_ne!(first, second);
    assert!(first.as_str().starts_with("snowfairy.view.terminal:"));
    assert!(second.as_str().starts_with("snowfairy.view.terminal:"));
}

#[test]
fn restored_hidden_instances_do_not_collide_with_new_tabs() {
    let view = ViewId::new(id::VIEW_TERMINAL);
    let mut original = ShellState::default();
    for index in [0, 1, 3] {
        original
            .layout
            .open_tab(
                ZonePosition::Bottom,
                PanelTab::tool_instance(view.clone(), format!("{}:{index}", view.as_str())),
            )
            .unwrap();
    }
    original.layout.set_zone_open(ZonePosition::Bottom, false);
    let saved = original.layout.capture();
    let mut restored = ShellState {
        layout: DockLayout::restore(&saved, |raw| {
            let client_state::TabRef::View { id, .. } = raw else {
                return None;
            };
            let view = id
                .strip_prefix("shared:")
                .or_else(|| id.split_once(':').map(|(view, _)| view))
                .unwrap_or(id.as_str());
            Some(PanelTab::tool_instance(view, id.clone()))
        })
        .unwrap(),
        ..Default::default()
    };
    for _ in 0..2 {
        let instance = restored.next_tool_instance(&view).unwrap();
        assert!(
            !original
                .panels()
                .iter()
                .any(|panel| panel.tabs.iter().any(|tab| tab.instance_id() == instance))
        );
        restored
            .layout
            .open_tab(
                ZonePosition::Main,
                PanelTab::tool_instance(view.clone(), instance),
            )
            .unwrap();
    }
    assert!(restored.layout.valid());
    assert!(!restored.layout.zone_open(ZonePosition::Bottom));
}
