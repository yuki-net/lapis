use super::*;
use types::extension_ui::CORE_OWNER;
use types::process::{ProcessKind, ProcessNode, ProcessOwner, ProcessRootId, ProcessSample};

fn node(pid: u32, depth: u16, name: &str) -> ProcessNode {
    ProcessNode {
        pid,
        parent_pid: None,
        name: name.into(),
        depth,
        cpu_centipercent: 0,
        memory_bytes: 0,
        started_at_ms: 0,
    }
}

fn root(origin: ProcessOrigin, pid: u32) -> ProcessRoot {
    ProcessRoot {
        root_id: ProcessRootId::try_new(format!("process-{pid}")).unwrap(),
        origin,
        kind: ProcessKind::Terminal,
        owner: ProcessOwner::terminal("terminal-1"),
        pid,
        label: "Terminal".into(),
        started_at_ms: 0,
        state: ProcessState::Running,
        cpu_centipercent: 0,
        memory_bytes: 0,
        samples: Vec::<ProcessSample>::new(),
        nodes: vec![node(pid, 0, "root"), node(pid + 1, 1, "child")],
        terminable: true,
    }
}

fn snapshot() -> ProcessSnapshot {
    ProcessSnapshot {
        sampled_at_ms: 0,
        roots: vec![
            root(ProcessOrigin::Host, 10),
            root(ProcessOrigin::Desktop, 20),
        ],
    }
}

#[test]
fn panel_content_is_a_valid_declaration_tree() {
    let tree = panel_tree();
    tree.validate(CORE_OWNER).unwrap();
    let json = serde_json::to_value(tree).unwrap();
    let encoded = json.to_string();
    assert!(encoded.contains("lapis.core.resources.refresh"));
    assert!(encoded.contains("processes.items"));
    assert!(encoded.contains("\"kind\":\"list\""));
}

#[test]
fn descriptor_references_the_declaration_tree() {
    let descriptor = super::super::descriptor();
    let panel = descriptor.contributions[0]
        .panel_ui
        .as_ref()
        .expect("resource manager must reference its panel tree");
    assert_eq!(panel.as_str(), "lapis.core.resources.panel");
}

#[test]
fn state_supplies_grouped_rows_and_status_bindings() {
    let mut panel = ProcessPanelState {
        snapshot: snapshot(),
        ..Default::default()
    };
    let state = panel_state(&panel);
    assert_eq!(
        state.get("processes.count").unwrap().as_text(),
        "2 owned roots"
    );
    let items = state.get("processes.items").unwrap().as_items();
    assert_eq!(items.len(), 2);
    assert!(items[0].get("show_origin").unwrap().as_bool());
    assert!(items[1].get("show_origin").unwrap().as_bool());
    assert_eq!(items[0].get("origin").unwrap().as_text(), "Host");
    assert_eq!(items[1].get("origin").unwrap().as_text(), "Desktop");
    assert_eq!(items[0].get("children").unwrap().as_items().len(), 1);
    assert!(panel.messages.refresh.is_empty());

    panel.begin_termination(ProcessRootId::try_new("process-10").unwrap());
    panel.messages.refresh_failed("refresh failed".into());
    let state = panel_state(&panel);
    let items = state.get("processes.items").unwrap().as_items();
    assert!(items[0].get("pending").unwrap().as_bool());
    assert!(!items[0].get("show_terminate").unwrap().as_bool());
    assert!(state.get("processes.refresh.show").unwrap().as_bool());
    assert_eq!(
        state.get("processes.refresh").unwrap().as_text(),
        "refresh failed"
    );
}
