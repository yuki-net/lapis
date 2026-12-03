use std::{fs, path::PathBuf};

use client_state::{
    ConversationRecord, ConversationRepository, ConversationViewState, DocumentViewState,
    WorkspaceViewState,
};
use client_terminal_state::RestoredTerminal;
use protocol_types::editor_core::ConversationId;
use protocol_types::terminal::TerminalStatus;

use crate::LocalConversationRepository;

#[test]
fn conversation_repository_round_trips_active_view_draft_and_terminal_summary() {
    let directory = tempfile::tempdir().unwrap();
    let repository = LocalConversationRepository::new(directory.path().join("nested/state.json"));
    let active = ConversationId::new("conversation-日本語");
    let records = vec![ConversationRecord {
        id: active.clone(),
        title: "調査 😀".to_owned(),
        workspace: WorkspaceViewState {
            root: Some(PathBuf::from("C:/作業/snowfairy")),
            active_path: Some(PathBuf::from("C:/作業/snowfairy/メモ.md")),
            active_document_id: None,
            open_documents: vec![DocumentViewState {
                path: PathBuf::from("C:/作業/snowfairy/メモ.md"),
                cursor_char: 7,
                draft_content: Some("未保存の内容😀".to_owned()),
                ..DocumentViewState::default()
            }],
        },
        view: ConversationViewState {
            show_panel_controls: false,
            ..ConversationViewState::default()
        },
        terminals: vec![RestoredTerminal {
            id: None,
            cwd: PathBuf::from("C:/作業/snowfairy"),
            status: TerminalStatus::Running,
            columns: 132,
            rows: 40,
        }],
        sub_root: None,
        active_worktree: None,
        source_role: Default::default(),
        other_workspace: None,
        other_terminals: Vec::new(),
        parked_sources: Vec::new(),
    }];

    repository
        .save(&Default::default(), &[], &records, &active)
        .unwrap();
    let restored = repository.load().unwrap();
    assert_eq!(restored, (Vec::new(), records, Some(active)));

    let mut with_layout = restored.1.clone();
    with_layout[0].view.layout = Some(client_state::ZoneLayoutViewState {
        version: client_state::ZONE_LAYOUT_VERSION,
        zones: Vec::new(),
        bottom_span_left: false,
        bottom_span_right: false,
    });
    let original = fs::read(&repository.path).unwrap();
    let mut current: serde_json::Value = serde_json::from_slice(&original).unwrap();
    current["records"][0]["view"]["layout"] =
        serde_json::to_value(&with_layout[0].view.layout).unwrap();
    fs::write(&repository.path, serde_json::to_vec(&current).unwrap()).unwrap();
    assert_eq!(repository.load().unwrap().1, with_layout);
    fs::write(&repository.path, original).unwrap();

    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(&repository.path).unwrap()).unwrap();
    let mut legacy = saved.clone();
    legacy["records"][0]["view"]["layout"] = serde_json::json!({"version":1,"root":{"Tabs":{"group":"group-1"}},"groups":[],"anchors":{}});
    legacy["records"][0]["view"]["panels"] =
        serde_json::json!([{"position":"left-panel","tabs":["old"]}]);
    legacy["records"][0]["view"]["active_tool"] = serde_json::json!("projects");
    fs::write(&repository.path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    assert_eq!(repository.load().unwrap(), restored);
    // 旧形式の Task モード/タスク別レイアウトは読み飛ばされ、現在の workbench 状態だけが残る。
    let mut old_workbench = saved.clone();
    old_workbench["records"][0]["view"]["workbench"]["mode"] = serde_json::json!("agent");
    old_workbench["records"][0]["view"]["workbench"]["ide_layout"] =
        serde_json::json!({"layout":{"version":1}, "panels":[], "show_panel_controls":true});
    old_workbench["records"][0]["view"]["workbench"]["task_layouts"] = serde_json::json!({"task-a":{"layout":{"version":1}, "panels":[], "show_panel_controls":true}});
    old_workbench["records"][0]["view"]["workbench"]["bindings"] =
        serde_json::json!([{"view":"terminal:terminal-1","scope":{"resource":"terminal-1"}}]);
    fs::write(
        &repository.path,
        serde_json::to_vec(&old_workbench).unwrap(),
    )
    .unwrap();
    let recovered = repository.load().unwrap();
    assert_eq!(recovered.1[0].workspace, restored.1[0].workspace);
    assert_eq!(
        recovered.1[0].view.workbench,
        client_state::WorkbenchViewState {
            bindings: vec![client_state::ViewBindingState {
                view: "terminal:terminal-1".into(),
                scope: client_state::ViewScopeState::Resource("terminal-1".into()),
            }],
        }
    );
    for invalid in [
        serde_json::json!("invalid"),
        serde_json::json!({}),
        serde_json::json!({"root":{"invalid":0},"groups":[]}),
    ] {
        let mut damaged = saved.clone();
        damaged["records"][0]["view"]["layout"] = invalid;
        fs::write(&repository.path, serde_json::to_vec(&damaged).unwrap()).unwrap();
        assert_eq!(repository.load().unwrap(), restored);
    }
    let mut structural = saved;
    let layout = serde_json::json!({"version":999,"root":{"Tabs":{"group":"missing"}},"groups":[],"anchors":{}});
    structural["records"][0]["view"]["layout"] = layout.clone();
    fs::write(&repository.path, serde_json::to_vec(&structural).unwrap()).unwrap();
    assert_eq!(repository.load().unwrap(), restored);
}

#[test]
fn concurrent_windows_cannot_overwrite_each_others_conversation_catalog() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("conversations.json");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let results = std::thread::scope(|scope| {
        let handles = ["first", "second"].map(|name| {
            let repository = LocalConversationRepository::new(path.clone());
            let barrier = barrier.clone();
            scope.spawn(move || {
                let expected = repository.load().unwrap();
                barrier.wait();
                let active = ConversationId::new(name);
                let result = repository.save(&expected, &[], &[], &active);
                (active, result)
            })
        });
        handles.map(|handle| handle.join().unwrap())
    });
    assert_eq!(
        results.iter().filter(|(_, result)| result.is_ok()).count(),
        1
    );
    let winner = results
        .into_iter()
        .find(|(_, result)| result.is_ok())
        .unwrap()
        .0;
    assert_eq!(
        LocalConversationRepository::new(path).load().unwrap().2,
        Some(winner)
    );
}
