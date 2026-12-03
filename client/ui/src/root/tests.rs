use super::*;
use crate::features::id;
use crate::workbench::{ViewInstanceKey, ViewScope, WorkbenchState};
use client_state::ConversationViewState;
use protocol_types::editor_core::ConversationId;
use protocol_types::extension_ui::ZonePosition;

#[test]
fn extension_view_default_zone_is_preserved() {
    use protocol_types::extension_ui::ContributedZone;
    assert_eq!(contributed_zone(ContributedZone::Main), ZonePosition::Main);
    assert_eq!(contributed_zone(ContributedZone::Left), ZonePosition::Left);
    assert_eq!(
        contributed_zone(ContributedZone::Bottom),
        ZonePosition::Bottom
    );
    assert_eq!(
        contributed_zone(ContributedZone::Right),
        ZonePosition::Right
    );
}

#[test]
fn view_visibility_waits_for_a_definitive_host_state() {
    struct Memory;
    impl protocol_types::settings::SettingsRepository for Memory {
        fn load(
            &self,
        ) -> Result<
            protocol_types::settings::SettingsDocument,
            protocol_types::settings::SettingsError,
        > {
            Ok(protocol_types::settings::SettingsDocument::empty(
                protocol_types::settings::SettingsScope::User,
            ))
        }
        fn save(
            &self,
            _: &protocol_types::settings::SettingsDocument,
        ) -> Result<(), protocol_types::settings::SettingsError> {
            Ok(())
        }
    }
    let settings = client_state::SettingsSession::load(std::sync::Arc::new(Memory)).unwrap();
    let session = settings.extension_contributions();
    let response = |active: Option<bool>| {
        serde_json::from_value(serde_json::json!({
            "extensions":[{"id":"snowfairy.terminal","version":"1.0.0","installed":true,"enabled":false,"active":active}],
            "contributions":[{"extension_id":"snowfairy.terminal",
                "declaration":{"schema":1,"translations":[{"target":"snowfairy.terminal","locale":"en-US","messages":{"terminal.title":"Terminal"}}]},
                "views":{"schema":1,"views":[{"id":"snowfairy.terminal.view","content_type":"example.grid.v1","title":"terminal.title","default_zone":"bottom"}]}}]
        })).unwrap()
    };
    let generation = session.begin_reload();
    let hidden = |snapshot: Option<&client_state::ExtensionContributionSnapshot>| {
        extension_view_hidden(snapshot, "snowfairy.terminal", "example.grid.v1")
    };
    assert_eq!(hidden(None), None);
    session.apply(generation, response(None)).unwrap();
    assert_eq!(hidden(session.snapshot().as_ref()), None);
    session.apply(generation, response(Some(false))).unwrap();
    assert_eq!(hidden(session.snapshot().as_ref()), Some(true));
    session.apply(generation, response(Some(true))).unwrap();
    assert_eq!(hidden(session.snapshot().as_ref()), Some(false));
    session
        .apply(
            generation,
            serde_json::from_value(serde_json::json!({
                "extensions": [], "contributions": []
            }))
            .unwrap(),
        )
        .unwrap();
    let snapshot = session.snapshot();
    assert_eq!(hidden(snapshot.as_ref()), Some(true));
    assert!(!extension_view_available(
        snapshot.as_ref(),
        "snowfairy.terminal",
        "example.grid.v1"
    ));
}

#[test]
fn workbench_publication_ignores_client_private_workspace_details() {
    let private = ConversationViewState {
        workspace: Some(client_state::SharedWorkspaceView {
            workspace_id: protocol_types::editor_core::WorkspaceId::new("workspace-1"),
            open_documents: Vec::new(),
            active_path: None,
            active_document_id: None,
        }),
        ..Default::default()
    };
    let changed_layout = ConversationViewState {
        show_panel_controls: false,
        ..private.clone()
    };

    assert_eq!(
        workbench_publish_view(&private),
        workbench_publish_view(&ConversationViewState::default())
    );
    assert_ne!(
        workbench_publish_view(&private),
        workbench_publish_view(&changed_layout)
    );
}

#[test]
fn workbench_publication_excludes_client_active_tabs() {
    let tab = client_state::TabRef::Document {
        id: protocol_types::editor_core::DocumentId::new("doc"),
    };
    let view = ConversationViewState {
        layout: Some(client_state::ZoneLayoutViewState {
            version: client_state::ZONE_LAYOUT_VERSION,
            zones: vec![client_state::ZoneViewState {
                position: "main".into(),
                open: true,
                extent_ratio: 1.0,
                layout: None,
                panels: vec![client_state::ZonePanelViewState {
                    id: "panel".into(),
                    tabs: vec![tab.clone()],
                    pinned_tabs: Vec::new(),
                    active_tab: Some(tab),
                    open: true,
                }],
            }],
            bottom_span_left: false,
            bottom_span_right: false,
        }),
        ..Default::default()
    };

    let published = workbench_publish_view(&view);
    assert_eq!(
        published.layout.unwrap().zones[0].panels[0].active_tab,
        None
    );
}

#[test]
fn missing_terminal_resource_owner_never_falls_back_to_current_conversation_record() {
    use client_state::ConversationRecord;
    use client_terminal_state::RestoredTerminal;
    let a = ConversationId::new("conversation-a");
    let b = ConversationId::new("conversation-b");
    let record = |conversation: ConversationId, resource: &str| ConversationRecord {
        title: conversation.as_str().into(),
        id: conversation,
        workspace: client_state::WorkspaceViewState::default(),
        view: Default::default(),
        terminals: vec![RestoredTerminal {
            id: Some(protocol_types::terminal::TerminalId::new(resource)),
            cwd: "workspace".into(),
            status: protocol_types::terminal::TerminalStatus::Running,
            columns: 80,
            rows: 24,
        }],
        sub_root: None,
        active_worktree: None,
        source_role: Default::default(),
        other_workspace: None,
        other_terminals: Vec::new(),
        parked_sources: Vec::new(),
    };
    let mut records = vec![
        record(a.clone(), "terminal-a"),
        record(b.clone(), "terminal-b"),
    ];
    let fixed = ViewScope::Resource("terminal-a".into());
    assert_eq!(
        terminal_context_target(Some(&fixed), &b, &records).map(|target| target.conversation),
        Some(a.clone())
    );
    records[0].terminals.clear();
    records[0].workspace.root = Some("changed-source".into());
    assert!(terminal_context_target(Some(&fixed), &a, &records).is_none());
    records.remove(0);
    assert!(terminal_context_target(Some(&fixed), &a, &records).is_none());
    // Resource 固定でないタブは現在の会話を使う。
    assert_eq!(
        terminal_context_target(Some(&ViewScope::SharedWorkbench), &b, &records)
            .map(|target| target.conversation),
        Some(b.clone())
    );
    assert_eq!(
        terminal_context_target(None, &b, &records).map(|target| target.conversation),
        Some(b)
    );
}

#[test]
fn terminal_resources_round_trip_and_report_corruption() {
    use super::workbench::terminal_summaries;
    use protocol_types::extension_ui::PersistedResource;
    let kind = crate::features::terminal::PERSISTED_RESOURCE_KIND;
    let saved = client_terminal_state::RestoredTerminal {
        id: Some(protocol_types::terminal::TerminalId::new("terminal-a")),
        cwd: "workspace".into(),
        status: protocol_types::terminal::TerminalStatus::Running,
        columns: 80,
        rows: 24,
    };
    let readable = PersistedResource::new(kind, &saved).unwrap();
    // 他機能の Resource は Terminal の破損として扱わない。
    let other = PersistedResource {
        kind: "git".into(),
        payload: serde_json::json!({ "id": 1 }),
    };
    assert_eq!(
        terminal_summaries(vec![readable.clone(), other]).unwrap(),
        vec![saved]
    );
    // kind が一致して payload を読めないときは、黙って落とさずエラーを返す。
    let corrupt = PersistedResource {
        kind: kind.into(),
        payload: serde_json::json!({ "id": 1 }),
    };
    assert!(terminal_summaries(vec![readable, corrupt]).is_err());
}

#[test]
fn resource_tabs_track_their_own_resource_without_rebinding_others() {
    // タブは自身の Resource を持ち、起動で個体IDが変わらないことを固定する。
    let tab = crate::shell::PanelTab::external(id::VIEW_TERMINAL, "terminal:one", None);
    let bound = tab.with_resource(Some("terminal-a".to_owned()));
    assert_eq!(tab.instance_id(), bound.instance_id());
    assert!(tab.resource().is_none());
    assert_eq!(bound.resource(), Some("terminal-a"));
    // 別のセッションを参照するタブは、独立したタブのまま共存する。
    let other = crate::shell::PanelTab::external(
        id::VIEW_TERMINAL,
        "terminal:two",
        Some("terminal-b".to_owned()),
    );
    assert_ne!(bound.instance_id(), other.instance_id());
}

#[test]
fn workbench_state_round_trips_resource_bindings() {
    let key =
        ViewInstanceKey::new(crate::shell::PanelTab::tool(id::VIEW_TERMINAL).stable_view_key())
            .unwrap();
    let mut state = WorkbenchState::default();
    state.bind_view(key.clone(), ViewScope::Resource("terminal-a".to_owned()));
    let mut view = ConversationViewState::default();
    state.persisted_view(&mut view);
    let mut restored = WorkbenchState::default();
    restored.restore_persisted(&view.workbench);
    assert_eq!(
        restored.view_scope(&key),
        Some(&ViewScope::Resource("terminal-a".to_owned()))
    );
}
