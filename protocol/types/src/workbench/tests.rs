use crate::editor_core::{DocumentId, WorkspaceId};
use crate::workspace::WorkspaceRelativePath;

use super::*;

#[test]
fn old_layout_without_workspace_round_trips_without_adding_a_new_field() {
    let old = serde_json::json!({"show_panel_controls": false});
    let view: ConversationViewState = serde_json::from_value(old).unwrap();
    assert!(view.workspace.is_none());
    let encoded = serde_json::to_value(view).unwrap();
    assert!(encoded.get("workspace").is_none());
}

#[test]
fn legacy_string_tabs_are_readable_and_new_tabs_are_resource_refs() {
    let old = serde_json::json!({
        "id": "panel-1",
        "tabs": [
            "document:doc-a",
            "tool:snowfairy.view.terminal:snowfairy.view.terminal:token"
        ],
        "pinned_tabs": ["document:doc-a"],
        "active_tab": "tool:snowfairy.view.terminal:snowfairy.view.terminal:token",
        "open": true
    });
    let panel: ZonePanelViewState = serde_json::from_value(old).unwrap();
    assert_eq!(
        panel.tabs,
        vec![
            TabRef::Document {
                id: DocumentId::new("doc-a")
            },
            TabRef::View {
                id: "snowfairy.view.terminal:token".into(),
                view: None,
            }
        ]
    );
    assert_eq!(panel.pinned_tabs, vec![panel.tabs[0].clone()]);
    assert_eq!(panel.active_tab, Some(panel.tabs[1].clone()));

    let encoded = serde_json::to_value(ZonePanelViewState {
        id: "panel-2".into(),
        tabs: vec![TabRef::Resource {
            view: Some("snowfairy.view.terminal".into()),
            id: "host-terminal".into(),
        }],
        pinned_tabs: Vec::new(),
        active_tab: None,
        open: true,
    })
    .unwrap();
    assert_eq!(
        encoded["tabs"][0],
        serde_json::json!({
            "kind": "resource",
            "view": "snowfairy.view.terminal",
            "id": "host-terminal"
        })
    );
    // 旧形式の terminal タブは View 未指定の外部 Resource として読む。
    let legacy: TabRef =
        serde_json::from_value(serde_json::json!({"kind": "terminal", "id": "host-terminal"}))
            .unwrap();
    assert_eq!(
        legacy,
        TabRef::Resource {
            view: None,
            id: "host-terminal".into()
        }
    );
    assert_eq!(legacy.legacy_terminal_id(), Some("host-terminal"));
}

fn tabs_layout(active: Option<TabRef>) -> ZoneLayoutViewState {
    let tabs = vec![
        TabRef::Document {
            id: DocumentId::new("doc-a"),
        },
        TabRef::Document {
            id: DocumentId::new("doc-b"),
        },
    ];
    ZoneLayoutViewState {
        version: ZONE_LAYOUT_VERSION,
        zones: vec![ZoneViewState {
            position: "main".into(),
            open: true,
            extent_ratio: 1.0,
            layout: None,
            panels: vec![ZonePanelViewState {
                id: "panel-1".into(),
                tabs,
                pinned_tabs: Vec::new(),
                active_tab: active,
                open: true,
            }],
        }],
        bottom_span_left: false,
        bottom_span_right: false,
    }
}

#[test]
fn shared_workbench_omits_client_active_tabs_and_keeps_local_selection() {
    let active = TabRef::Document {
        id: DocumentId::new("doc-a"),
    };
    let layout = tabs_layout(Some(active.clone()));
    let local = layout.clone();
    let view = ConversationViewState {
        layout: Some(layout.clone()),
        workspace: Some(SharedWorkspaceView {
            workspace_id: WorkspaceId::new("workspace-1"),
            open_documents: Vec::new(),
            active_path: None,
            active_document_id: None,
        }),
        ..Default::default()
    };

    let shared = view.for_shared_workbench();
    assert!(shared.workspace.is_none());
    assert_eq!(
        shared.layout.as_ref().unwrap().zones[0].panels[0].active_tab,
        None
    );
    assert_eq!(
        shared.layout.as_ref().unwrap().zones[0].panels[0].tabs,
        local.zones[0].panels[0].tabs
    );

    let mut restored = shared.layout.unwrap();
    restored.retain_active_tabs_from(&local);
    assert_eq!(restored, local);
}

#[test]
fn active_selection_matches_old_and_new_view_references_without_changing_shared_tab() {
    let legacy = TabRef::View {
        id: "opaque".into(),
        view: None,
    };
    let modern = TabRef::View {
        id: "opaque".into(),
        view: Some("example.view".into()),
    };
    let mut local = tabs_layout(None);
    local.zones[0].panels[0].tabs = vec![modern.clone()];
    local.zones[0].panels[0].active_tab = Some(modern.clone());
    let mut remote = local.clone();
    remote.zones[0].panels[0].tabs = vec![legacy.clone()];
    remote.zones[0].panels[0].active_tab = None;
    remote.retain_active_tabs_from(&local);
    assert_eq!(remote.zones[0].panels[0].active_tab, Some(legacy));
    remote.zones[0].panels[0].tabs = vec![TabRef::View {
        id: "opaque".into(),
        view: Some("other.view".into()),
    }];
    remote.zones[0].panels[0].active_tab = None;
    remote.retain_active_tabs_from(&local);
    assert!(remote.zones[0].panels[0].active_tab.is_none());
}

#[test]
fn ambiguous_old_instance_ids_do_not_inherit_a_view_owner() {
    let mut previous = tabs_layout(None);
    previous.zones[0].panels[0].tabs = vec![
        TabRef::View {
            id: "duplicate".into(),
            view: Some("example.one".into()),
        },
        TabRef::View {
            id: "duplicate".into(),
            view: Some("example.two".into()),
        },
    ];
    let mut next = previous.clone();
    next.zones[0].panels[0].tabs = vec![TabRef::View {
        id: "duplicate".into(),
        view: None,
    }];
    next.preserve_view_ids_from(&previous);
    assert!(matches!(
        &next.zones[0].panels[0].tabs[0],
        TabRef::View { view: None, .. }
    ));
}

#[test]
fn view_owner_is_inherited_from_the_previous_layout() {
    let tab = |view: Option<&str>| TabRef::View {
        id: "same".into(),
        view: view.map(str::to_owned),
    };
    let mut previous = tabs_layout(None);
    previous.zones[0].panels[0].tabs = vec![tab(Some("example.a"))];
    let mut next = previous.clone();
    next.zones[0].panels[0].tabs = vec![tab(None)];
    next.preserve_view_ids_from(&previous);
    assert!(
        matches!(&next.zones[0].panels[0].tabs[0], TabRef::View { view: Some(view), .. } if view == "example.a")
    );
}

#[test]
fn session_view_drops_unsaved_content_and_keeps_the_placement() {
    let path = WorkspaceRelativePath::parse("src/main.rs").unwrap();
    let shared = SharedWorkspaceView {
        workspace_id: WorkspaceId::new("workspace-1"),
        open_documents: vec![SharedDocumentView {
            document_id: Some(DocumentId::new("document-1")),
            path: Some(path.clone()),
            cursor_char: 4,
            selection_start: 2,
            selection_end: 6,
            scroll_x: 1.5,
            scroll_y: 32.0,
            draft_content: Some("未保存".into()),
        }],
        active_path: Some(path.clone()),
        active_document_id: Some(DocumentId::new("document-1")),
    };

    let view = WorkspaceView::from_shared(&shared);

    assert_eq!(view.active_path, Some(path));
    assert_eq!(
        view.open_documents,
        vec![WorkspaceDocumentView {
            document_id: Some(DocumentId::new("document-1")),
            path: Some(WorkspaceRelativePath::parse("src/main.rs").unwrap()),
            cursor_char: 4,
            selection_start: 2,
            selection_end: 6,
            scroll_x: 1.5,
            scroll_y: 32.0,
        }]
    );
    assert!(
        !serde_json::to_string(&view).unwrap().contains("draft"),
        "未保存内容は共有しない"
    );
}

#[test]
fn stale_update_does_not_replace_the_accepted_view() {
    let mut state = VersionedViewState::default();
    let first = ConversationViewState {
        show_panel_controls: false,
        ..Default::default()
    };
    assert_eq!(state.update(0, first.clone()), Ok(1));
    assert_eq!(
        state.update(0, ConversationViewState::default()),
        Err(ViewUpdateError::Conflict {
            expected: 0,
            actual: 1
        })
    );
    assert_eq!(state.view, Some(first));
    assert_eq!(state.revision, 1);
}

#[test]
fn overflow_does_not_replace_the_view() {
    let mut state = VersionedViewState {
        revision: u64::MAX,
        ..Default::default()
    };
    let previous = state.clone();
    let next = ConversationViewState {
        show_panel_controls: false,
        ..Default::default()
    };
    assert_eq!(
        state.update(u64::MAX, next),
        Err(ViewUpdateError::RevisionOverflow)
    );
    assert_eq!(state, previous);
}
