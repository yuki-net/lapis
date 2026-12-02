use crate::{DockLayout, PanelTab, ShellState, ViewInstanceId, extension_ui::FeatureRegistry};
use desktop_client::{
    ConversationViewState, DocumentTab, PanelLayoutViewState, TabRef, ZoneLayoutViewState,
};
use types::extension_ui::{ViewId, ZonePosition};

/// Host Terminal を参照する旧 Terminal タブの個体接頭辞。
///
/// 旧保存値は Resource の種類を View 名で持たないため、読み込み時だけこの
/// 接頭辞で個体を作る。新形式は View の宣言から個体名を決める。
const TERMINAL_INSTANCE_PREFIX: &str = "terminal:";

pub fn capture_view_state(shell: &ShellState) -> ConversationViewState {
    ConversationViewState {
        // 構造（タブ・Panel 構成）は Window 幅に関係なく共有する。
        // 寸法は端末ローカルで、受け手は適用時に自分の値を保つ。
        layout: Some(shell.layout.capture()),
        show_panel_controls: shell.show_panel_controls,
        workbench: Default::default(),
        workspace: None,
    }
}

pub fn apply_view_state(
    mut view: ConversationViewState,
    shell: &mut ShellState,
    documents: &[DocumentTab],
    registry: &FeatureRegistry,
) {
    // 共有状態に含まれないアクティブタブは、このClientの現在の選択を残す。
    let local_layout = shell.layout.capture();
    if let Some(layout) = view.layout.as_mut() {
        for panel in layout.zones.iter_mut().flat_map(|zone| &mut zone.panels) {
            for tab in panel
                .tabs
                .iter_mut()
                .chain(&mut panel.pinned_tabs)
                .chain(panel.active_tab.iter_mut())
            {
                match tab {
                    TabRef::View {
                        view: Some(view), ..
                    }
                    | TabRef::Resource {
                        view: Some(view), ..
                    } => {
                        *view = registry
                            .resolve_view(&ViewId::new(view.as_str()))
                            .as_str()
                            .to_owned();
                    }
                    _ => {}
                }
            }
        }
        layout.retain_active_tabs_from(&local_layout);
        preserve_local_dimensions(layout, &local_layout);
    }
    let restored = view.layout.as_ref().and_then(|layout| {
        DockLayout::restore(layout, |reference| {
            let tab = deserialize_panel_tab(reference, registry)?;
            match &tab {
                PanelTab::Document(id) => documents.iter().any(|document| &document.id == id),
                // 外部 Resource を参照するタブは、Resource の実在確認を再アタッチ時に任せ、
                // 参照 ID だけで復元する。どの View が参照するかは宣言から決まる。
                PanelTab::Tool { resource, .. } if resource.is_some() => true,
                PanelTab::Tool { view, .. } => {
                    [
                        ZonePosition::Main,
                        ZonePosition::Left,
                        ZonePosition::Bottom,
                        ZonePosition::Right,
                    ]
                    .into_iter()
                    .flat_map(|position| registry.zone_contributions(position))
                    .any(|contribution| contribution.view.as_ref() == Some(view))
                        || matches!(reference, TabRef::View { view: Some(_), .. })
                }
            }
            .then_some(tab)
        })
    });
    shell.layout = restored.unwrap_or_default();
    shell.unregistered_view_types = shell
        .layout
        .placements()
        .into_iter()
        .filter_map(|(tab, _)| tab.view_id().cloned())
        .filter(|view| registry.declaration(view).is_none())
        .collect();
    shell.show_panel_controls = view.show_panel_controls;
    shell.synchronize_documents(documents);
}

/// 共有された配置から構造だけを取り込み、寸法はこの端末の値を残す。
///
/// 構造は Host が共有する正本で、Zone の比率や Panel の配列比率は端末ごとに異なる。
fn preserve_local_dimensions(incoming: &mut ZoneLayoutViewState, local: &ZoneLayoutViewState) {
    for zone in &mut incoming.zones {
        let Some(local_zone) = local
            .zones
            .iter()
            .find(|candidate| candidate.position == zone.position)
        else {
            continue;
        };
        zone.extent_ratio = local_zone.extent_ratio;
        if let (Some(incoming_layout), Some(local_layout)) = (&mut zone.layout, &local_zone.layout)
        {
            preserve_arrangement_weights(incoming_layout, local_layout);
        }
    }
}

/// Panel 構成が同じ配列だけ、この端末の比率を残す。
/// 構成が変わった配列は新しい構造として共有値を使う。
fn preserve_arrangement_weights(incoming: &mut PanelLayoutViewState, local: &PanelLayoutViewState) {
    if !same_panel_structure(incoming, local) {
        return;
    }
    let (
        PanelLayoutViewState::Arrangement {
            children: incoming_children,
            weights: incoming_weights,
            ..
        },
        PanelLayoutViewState::Arrangement {
            children: local_children,
            weights: local_weights,
            ..
        },
    ) = (incoming, local)
    else {
        return;
    };
    if incoming_weights.len() != local_weights.len() {
        return;
    }
    incoming_weights.clone_from(local_weights);
    for (incoming_child, local_child) in incoming_children.iter_mut().zip(local_children) {
        preserve_arrangement_weights(incoming_child, local_child);
    }
}

/// Panel ID の並びと入れ子の軸が同じなら同じ構造とみなす。
fn same_panel_structure(a: &PanelLayoutViewState, b: &PanelLayoutViewState) -> bool {
    match (a, b) {
        (PanelLayoutViewState::Panel { id: a }, PanelLayoutViewState::Panel { id: b }) => a == b,
        (
            PanelLayoutViewState::Arrangement {
                direction: a_direction,
                children: a_children,
                ..
            },
            PanelLayoutViewState::Arrangement {
                direction: b_direction,
                children: b_children,
                ..
            },
        ) => {
            a_direction == b_direction
                && a_children.len() == b_children.len()
                && a_children
                    .iter()
                    .zip(b_children)
                    .all(|(a, b)| same_panel_structure(a, b))
        }
        _ => false,
    }
}

fn deserialize_panel_tab(value: &TabRef, registry: &FeatureRegistry) -> Option<PanelTab> {
    match value {
        TabRef::Document { id } => Some(PanelTab::Document(id.clone())),
        TabRef::Resource { view, id } => {
            // View 未指定の旧形式は Terminal として保存されていた。
            let view = view
                .as_deref()
                .map(|view| registry.resolve_view(&ViewId::new(view)))
                .or_else(|| {
                    let terminal = registry.resolve_view(&ViewId::new(crate::ids::VIEW_TERMINAL));
                    (value.legacy_terminal_id().is_some()
                        && registry.declaration(&terminal).is_some_and(|declaration| {
                            declaration.tab_reference
                                == types::extension_ui::TabReference::ExternalResource
                        }))
                    .then_some(terminal)
                })?;
            let instance = if view == registry.resolve_view(&ViewId::new(crate::ids::VIEW_TERMINAL))
            {
                ViewInstanceId::new(format!("{TERMINAL_INSTANCE_PREFIX}{id}"))
            } else {
                ViewInstanceId::new(format!(
                    "resource:{}:{}:{id}",
                    view.as_str().len(),
                    view.as_str()
                ))
            };
            Some(PanelTab::external(view, instance, Some(id.clone())))
        }
        TabRef::View { id, view } => {
            if id.is_empty() {
                return None;
            }
            // ViewInstanceIdは "shared:<view>" か "<view>:<token>" の形を取る。
            let view = view.as_deref().unwrap_or_else(|| {
                id.strip_prefix("shared:")
                    .or_else(|| id.split_once(':').map(|(view, _)| view))
                    .unwrap_or(id.as_str())
            });
            if view.is_empty() {
                return None;
            }
            Some(PanelTab::tool_instance(
                registry.resolve_view(&ViewId::new(view)),
                id.clone(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PanelId;
    use desktop_client::{ZonePanelViewState, ZoneViewState};
    use ui_kit::layout_profile::LayoutProfile;

    #[test]
    fn arbitrary_instance_id_restores_with_its_declared_view() {
        use types::extension_ui::{FeatureDescriptor, UiContribution, UiSlot};
        let mut registry = crate::test_support::registry();
        registry
            .register(
                FeatureDescriptor::core("example").contributes(
                    UiContribution::view(
                        "example.view",
                        UiSlot::BottomDock,
                        "Example",
                        "example",
                        0,
                    )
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
        use types::extension_ui::{FeatureDescriptor, UiContribution, UiSlot};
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
        let new = ViewId::new("lapis.terminal.view");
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
        use types::extension_ui::{FeatureDescriptor, UiContribution, UiSlot};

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
            id: types::editor_core::DocumentId::new("unsaved"),
            display_name: "Untitled".into(),
            path: None,
            dirty: true,
            external_change: types::document::ExternalChange::Unchanged,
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

    #[test]
    fn compact_captures_the_same_structure_as_wide() {
        let tab = PanelTab::tool(crate::ids::VIEW_SEARCH);
        let mut compact = ShellState::default();
        compact.layout_profile.set(LayoutProfile::Compact);
        compact
            .layout
            .open_tab(ZonePosition::Main, tab.clone())
            .unwrap();
        compact.layout.set_tab_pinned(&tab, true);
        let mut wide = ShellState::default();
        wide.layout_profile.set(LayoutProfile::Wide);
        wide.layout
            .open_tab(ZonePosition::Main, tab.clone())
            .unwrap();
        wide.layout.set_tab_pinned(&tab, true);

        let compact_layout = capture_view_state(&compact)
            .layout
            .expect("Compactも構造を共有する");
        let wide_layout = capture_view_state(&wide).layout.unwrap();
        assert_eq!(
            without_dimensions(&compact_layout),
            without_dimensions(&wide_layout)
        );
        assert_eq!(
            tab_order(&compact, &main_panel(&compact)),
            tab_order(&wide, &main_panel(&wide))
        );
        assert_eq!(tab_order(&compact, &main_panel(&compact)), vec![tab]);
    }

    fn document(id: &str) -> DocumentTab {
        DocumentTab {
            id: types::editor_core::DocumentId::new(id),
            display_name: id.into(),
            path: None,
            dirty: false,
            external_change: types::document::ExternalChange::Unchanged,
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

    #[test]
    fn desktop_and_web_restore_the_same_tab_composition() {
        let document_a = document("doc-a");
        let document_b = document("doc-b");
        let documents = vec![document_a.clone(), document_b.clone()];
        let registry = crate::test_support::registry();
        let tab_a = PanelTab::Document(document_a.id.clone());
        let tab_b = PanelTab::Document(document_b.id.clone());
        let search = PanelTab::tool(crate::ids::VIEW_SEARCH);
        let files = PanelTab::tool(crate::ids::VIEW_FILES);

        let mut desktop = ShellState::default();
        desktop.layout_profile.set(LayoutProfile::Wide);
        desktop
            .layout
            .open_tab(ZonePosition::Main, tab_b.clone())
            .unwrap();
        desktop
            .layout
            .open_tab(ZonePosition::Main, tab_a.clone())
            .unwrap();
        assert!(desktop.layout.set_tab_pinned(&tab_a, true));
        desktop
            .layout
            .open_tab(ZonePosition::Right, search.clone())
            .unwrap();
        let files_panel = desktop.layout.find_tab(&files).unwrap();
        assert!(desktop.layout.set_panel_open(&files_panel, false));

        // Desktopの配置をJSON経由で渡し、Webが同じタブ構成を復元する。
        let shared: ConversationViewState = serde_json::from_str(
            &serde_json::to_string(&capture_view_state(&desktop).for_shared_workbench()).unwrap(),
        )
        .unwrap();
        let mut web = ShellState::default();
        web.layout_profile.set(LayoutProfile::Wide);
        apply_view_state(shared, &mut web, &documents, &registry);

        assert_eq!(shared_structure(&web), shared_structure(&desktop));
        assert_eq!(
            tab_order(&web, &main_panel(&web)),
            vec![tab_a.clone(), tab_b.clone()]
        );
        assert!(web.layout.tab_is_pinned(&tab_a));
        assert!(
            !web.layout
                .panel(&web.layout.find_tab(&files).unwrap())
                .unwrap()
                .open
        );

        // Webでタブを動かした構成もDesktopへ同じ形で反映する。
        web.layout
            .move_tab_to_zone(
                ZonePosition::Right,
                tab_b.clone(),
                ui_kit::time::Instant::now(),
            )
            .unwrap();
        apply_view_state(
            capture_view_state(&web).for_shared_workbench(),
            &mut desktop,
            &documents,
            &registry,
        );

        assert_eq!(shared_structure(&desktop), shared_structure(&web));
        assert_eq!(tab_order(&desktop, &main_panel(&desktop)), vec![tab_a]);
        let right = desktop.layout.find_tab(&search).unwrap();
        assert_eq!(tab_order(&desktop, &right), vec![search, tab_b]);
    }

    fn document_ref(id: &str) -> TabRef {
        TabRef::Document {
            id: types::editor_core::DocumentId::new(id),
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
            version: desktop_client::ZONE_LAYOUT_VERSION,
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

    #[test]
    fn shared_dimensions_are_ignored_and_local_dimensions_are_kept() {
        let registry = crate::test_support::registry();
        let mut local = ShellState::default();
        local.layout_profile.set(LayoutProfile::Wide);
        // この端末の寸法は共有値と独立に決まる。
        let maximum = f32::from(ui_kit::tokens::size::DEFAULT_WINDOW_WIDTH);
        assert!(
            local
                .layout
                .resize_zone(ZonePosition::Right, 0.24 * maximum, maximum, false)
        );
        let local_extent = zone(&capture_view_state(&local).layout.unwrap(), "right").extent_ratio;

        // 共有値の寸法は取り込まず、新しい配列の比率だけを採用する。
        apply_view_state(
            ConversationViewState {
                layout: Some(shared_layout(
                    0.5,
                    vec![0.3, 0.7],
                    vec![document_ref("doc-a")],
                    vec![true, true],
                )),
                ..Default::default()
            },
            &mut local,
            &document_set(&["doc-a", "doc-c", "doc-d", "doc-e"]),
            &registry,
        );
        let first = capture_view_state(&local).layout.unwrap();
        assert_eq!(zone(&first, "right").extent_ratio, local_extent);
        assert_eq!(arrangement_weights(&first, "right"), vec![0.3, 0.7]);

        // 別の端末が別の寸法と構成で共有しても、構造だけを取り込む。
        apply_view_state(
            ConversationViewState {
                layout: Some(shared_layout(
                    0.4,
                    vec![0.9, 0.1],
                    vec![document_ref("doc-b"), document_ref("doc-a")],
                    vec![true, false],
                )),
                ..Default::default()
            },
            &mut local,
            &document_set(&["doc-a", "doc-b", "doc-c", "doc-d", "doc-e"]),
            &registry,
        );
        let applied = capture_view_state(&local).layout.unwrap();
        assert_eq!(
            zone(&applied, "main").panels[0].tabs,
            vec![document_ref("doc-b"), document_ref("doc-a")]
        );
        assert!(!zone(&applied, "right").panels[1].open);
        assert_eq!(zone(&applied, "right").extent_ratio, local_extent);
        assert_eq!(arrangement_weights(&applied, "right"), vec![0.3, 0.7]);

        // Panel 数が変わる新しい構造では、共有側の比率をそのまま使う。
        apply_view_state(
            ConversationViewState {
                layout: Some(shared_layout(
                    0.3,
                    vec![0.2, 0.3, 0.5],
                    vec![document_ref("doc-a")],
                    vec![true, true, true],
                )),
                ..Default::default()
            },
            &mut local,
            &document_set(&["doc-a", "doc-c", "doc-d", "doc-e", "doc-f"]),
            &registry,
        );
        let restructured = capture_view_state(&local).layout.unwrap();
        assert_eq!(zone(&restructured, "right").extent_ratio, local_extent);
        assert_eq!(
            arrangement_weights(&restructured, "right"),
            vec![0.2, 0.3, 0.5]
        );
    }

    #[test]
    fn compact_view_restores_its_structure_on_a_wide_shell() {
        let documents = vec![document("doc-a")];
        let registry = crate::test_support::registry();
        let mut compact = ShellState::default();
        compact.layout_profile.set(LayoutProfile::Compact);
        compact
            .layout
            .open_tab(
                ZonePosition::Main,
                PanelTab::Document(documents[0].id.clone()),
            )
            .unwrap();
        let expected = shared_structure(&compact);
        assert!(!zone(&expected, "left").panels.is_empty());

        let shared = capture_view_state(&compact).for_shared_workbench();
        let mut wide = ShellState::default();
        wide.layout_profile.set(LayoutProfile::Wide);
        apply_view_state(shared, &mut wide, &documents, &registry);

        assert!(wide.layout.valid());
        assert_eq!(shared_structure(&wide), expected);
        assert_eq!(
            tab_order(&compact, &main_panel(&compact)),
            tab_order(&wide, &main_panel(&wide))
        );
    }

    #[test]
    fn active_tab_stays_independent_per_client() {
        let document_a = document("doc-a");
        let document_b = document("doc-b");
        let documents = vec![document_a.clone(), document_b.clone()];
        let registry = crate::test_support::registry();
        let tab_a = PanelTab::Document(document_a.id.clone());
        let tab_b = PanelTab::Document(document_b.id.clone());

        let mut desktop = ShellState::default();
        desktop.layout_profile.set(LayoutProfile::Wide);
        desktop
            .layout
            .open_tab(ZonePosition::Main, tab_b.clone())
            .unwrap();
        desktop
            .layout
            .open_tab(ZonePosition::Main, tab_a.clone())
            .unwrap();
        let desktop_main = main_panel(&desktop);
        assert_eq!(
            desktop.layout.panel(&desktop_main).unwrap().active,
            Some(tab_a.clone())
        );

        // 共有状態にはアクティブタブを含めないため、Webは先頭タブを選ぶ。
        let mut web = ShellState::default();
        web.layout_profile.set(LayoutProfile::Wide);
        apply_view_state(
            capture_view_state(&desktop).for_shared_workbench(),
            &mut web,
            &documents,
            &registry,
        );
        assert_eq!(
            web.layout.panel(&main_panel(&web)).unwrap().active,
            Some(tab_b.clone())
        );
        assert_eq!(
            desktop.layout.panel(&desktop_main).unwrap().active,
            Some(tab_a.clone())
        );

        // Webの選択を同期してもDesktopの選択は変わらない。
        apply_view_state(
            capture_view_state(&web).for_shared_workbench(),
            &mut desktop,
            &documents,
            &registry,
        );
        assert_eq!(
            desktop.layout.panel(&main_panel(&desktop)).unwrap().active,
            Some(tab_a)
        );
        assert_eq!(
            web.layout.panel(&main_panel(&web)).unwrap().active,
            Some(tab_b.clone())
        );

        // Desktopの選択を同期してもWebの選択は変わらない。
        apply_view_state(
            capture_view_state(&desktop).for_shared_workbench(),
            &mut web,
            &documents,
            &registry,
        );
        assert_eq!(
            web.layout.panel(&main_panel(&web)).unwrap().active,
            Some(tab_b)
        );
    }
}
