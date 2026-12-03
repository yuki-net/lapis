use super::*;

#[test]
fn arbitrary_instance_id_restores_with_its_declared_view() {
    use protocol_types::extension_ui::{FeatureDescriptor, UiContribution, UiSlot};
    let mut registry = crate::test_support::registry();
    registry
        .register(
            FeatureDescriptor::core("example").contributes(
                UiContribution::view("example.view", UiSlot::BottomDock, "Example", "example", 0)
                    .multiple_instances(),
            ),
        )
        .unwrap();
    let tab = PanelTab::tool_instance("example.view", "opaque-instance");
    let mut original = ShellState::default();
    original.layout_profile.set(LayoutProfile::Wide);
    original
        .layout
        .open_tab(ZonePosition::Bottom, tab.clone())
        .unwrap();
    original.layout.set_tab_pinned(&tab, true);
    let saved = serde_json::to_string(&capture_view_state(&original)).unwrap();
    let decoded = serde_json::from_str(&saved).unwrap();
    let mut restored = ShellState::default();
    restored.layout_profile.set(LayoutProfile::Wide);
    apply_view_state(decoded, &mut restored, &[], &registry);
    assert!(restored.layout.find_tab(&tab).is_some());
    assert!(restored.layout.tab_is_pinned(&tab));
    let legacy: TabRef =
        serde_json::from_str(r#"{"kind":"view","id":"example.view:old"}"#).unwrap();
    assert_eq!(
        deserialize_panel_tab(&legacy, &registry)
            .unwrap()
            .view_id()
            .unwrap()
            .as_str(),
        "example.view"
    );
}

#[test]
fn pending_extension_tabs_survive_until_the_view_is_registered() {
    use protocol_types::extension_ui::{FeatureDescriptor, UiContribution, UiSlot};
    let mut registry = crate::test_support::registry();
    let pending = PanelTab::tool_instance("example.later.view", "opaque-id");
    let resource = PanelTab::external("example.later.view", "other-id", Some("session".into()));
    let mut original = ShellState::default();
    original.layout_profile.set(LayoutProfile::Wide);
    original
        .layout
        .open_tab(ZonePosition::Bottom, pending.clone())
        .unwrap();
    original
        .layout
        .open_tab(ZonePosition::Bottom, resource.clone())
        .unwrap();
    let saved = capture_view_state(&original);
    let mut restored = ShellState::default();
    restored.layout_profile.set(LayoutProfile::Wide);
    apply_view_state(saved, &mut restored, &[], &registry);
    assert!(restored.layout.find_tab(&pending).is_some());
    let restored_resource = restored
        .layout
        .placements()
        .into_iter()
        .map(|(tab, _)| tab)
        .find(|tab| tab.resource() == Some("session"))
        .unwrap();
    assert!(!restored.view_visible(&pending));
    assert!(!restored.view_visible(&restored_resource));
    let persisted = capture_view_state(&restored);
    registry
        .register(
            FeatureDescriptor::core("example.later").contributes(
                UiContribution::view(
                    "example.later.view",
                    UiSlot::BottomDock,
                    "Example",
                    "example",
                    0,
                )
                .multiple_instances(),
            ),
        )
        .unwrap();
    apply_view_state(persisted, &mut restored, &[], &registry);
    assert!(restored.layout.find_tab(&pending).is_some());
    assert!(restored.view_visible(&pending));
    assert!(restored.view_visible(&restored_resource));
}

#[test]
fn old_terminal_view_reference_restores_to_declared_id_with_pin() {
    let mut registry = crate::test_support::registry();
    let old = ViewId::new(crate::ids::VIEW_TERMINAL);
    let new = ViewId::new("snowfairy.terminal.view");
    let tab = PanelTab::external(old.clone(), "terminal:before", Some("session".into()));
    let mut original = ShellState::default();
    original.layout_profile.set(LayoutProfile::Wide);
    original
        .layout
        .open_tab(ZonePosition::Bottom, tab.clone())
        .unwrap();
    original.layout.set_tab_pinned(&tab, true);
    let saved = capture_view_state(&original);
    assert!(registry.rekey_view(&old, &new));
    let mut restored = ShellState::default();
    restored.layout_profile.set(LayoutProfile::Wide);
    apply_view_state(saved, &mut restored, &[], &registry);
    let tab = restored
        .layout
        .placements()
        .into_iter()
        .map(|(tab, _)| tab)
        .find(|tab| tab.resource() == Some("session"))
        .unwrap();
    assert_eq!(tab.view_id(), Some(&new));
    assert!(restored.layout.tab_is_pinned(&tab));
}

#[test]
fn external_resources_restore_per_view_and_legacy_terminal_keeps_its_owner() {
    use protocol_types::extension_ui::{FeatureDescriptor, UiContribution, UiSlot};

    let mut registry = crate::test_support::registry();
    registry
        .register(
            FeatureDescriptor::core("aaa.example").contributes(
                UiContribution::view(
                    "aaa.example.view",
                    UiSlot::BottomDock,
                    "Example",
                    "example",
                    0,
                )
                .references_external_resource(),
            ),
        )
        .unwrap();
    let resource = |view: Option<&str>| TabRef::Resource {
        view: view.map(str::to_owned),
        id: "same-id".to_owned(),
    };
    let legacy = deserialize_panel_tab(&resource(None), &registry).unwrap();
    let terminal =
        deserialize_panel_tab(&resource(Some(crate::ids::VIEW_TERMINAL)), &registry).unwrap();
    let other = deserialize_panel_tab(&resource(Some("aaa.example.view")), &registry).unwrap();
    assert_eq!(legacy, terminal);
    assert_eq!(
        legacy.view_id().unwrap().as_str(),
        crate::ids::VIEW_TERMINAL
    );
    assert_ne!(other.instance_id(), terminal.instance_id());
    assert_eq!(other.view_id().unwrap().as_str(), "aaa.example.view");
}

#[test]
fn broken_layout_keeps_dirty_documents_in_the_default_zone() {
    let mut shell = ShellState::default();
    let document = DocumentTab {
        id: protocol_types::editor_core::DocumentId::new("unsaved"),
        display_name: "Untitled".into(),
        path: None,
        dirty: true,
        external_change: protocol_types::document::ExternalChange::Unchanged,
        encoding: Default::default(),
        active: true,
    };
    let view = ConversationViewState {
        layout: Some(ZoneLayoutViewState {
            version: 999,
            zones: Vec::new(),
            bottom_span_left: false,
            bottom_span_right: false,
        }),
        ..Default::default()
    };
    apply_view_state(
        view,
        &mut shell,
        std::slice::from_ref(&document),
        &crate::test_support::registry(),
    );
    let tab = PanelTab::Document(document.id.clone());
    assert_eq!(
        shell
            .layout
            .placements()
            .iter()
            .filter(|(placed, _)| placed == &tab)
            .count(),
        1
    );
    assert!(document.dirty);
    assert!(shell.layout.valid());
}
