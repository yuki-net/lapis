use std::collections::BTreeSet;
use std::sync::Arc;

use super::*;
use crate::client_adapter::ClientWorker;
use crate::features::resource_manager::{ProcessWorker, ResourceManagerFeature};
use client_state::ProcessSession;
use types::editor_core::WorkspaceId;
use types::extension_ui::{CORE_OWNER, UiBinding, UiItem, UiNode, UiNodeKind, UiState, UiValue};
use types::process::{
    ProcessConnection, ProcessError, ProcessKind, ProcessNode, ProcessOwner, ProcessRootId,
    ProcessSample,
};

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
    assert_eq!(panel.as_str(), PANEL_ID);
    assert_eq!(panel_tree().root.id.as_str(), PANEL_ID);
}

#[test]
fn state_supplies_grouped_rows_and_status_bindings() {
    let mut panel = ProcessPanelState {
        snapshot: snapshot(),
        ..Default::default()
    };
    let state = panel_state(&panel);
    assert_eq!(
        state.get("processes.count").unwrap().text().unwrap(),
        "2 owned roots"
    );
    let items = state.get("processes.items").unwrap().items().unwrap();
    assert_eq!(items.len(), 2);
    assert!(items[0].get("show_origin").unwrap().boolean().unwrap());
    assert!(items[1].get("show_origin").unwrap().boolean().unwrap());
    assert_eq!(items[0].get("origin").unwrap().text().unwrap(), "Host");
    assert_eq!(items[1].get("origin").unwrap().text().unwrap(), "Desktop");
    assert_eq!(items[0].get("children").unwrap().items().unwrap().len(), 1);
    assert!(panel.messages.refresh.is_empty());

    panel.begin_termination(ProcessRootId::try_new("process-10").unwrap());
    panel.messages.refresh_failed("refresh failed".into());
    let state = panel_state(&panel);
    let items = state.get("processes.items").unwrap().items().unwrap();
    assert!(items[0].get("pending").unwrap().boolean().unwrap());
    assert!(!items[0].get("show_terminate").unwrap().boolean().unwrap());
    assert!(
        state
            .get("processes.refresh.show")
            .unwrap()
            .boolean()
            .unwrap()
    );
    assert_eq!(
        state.get("processes.refresh").unwrap().text().unwrap(),
        "refresh failed"
    );
}

fn collect_state_keys(node: &UiNode, keys: &mut BTreeSet<String>) {
    if let Some(binding) = &node.visible {
        record_state_key(binding, keys);
    }
    match &node.kind {
        UiNodeKind::Column(container) | UiNodeKind::Row(container) => {
            for child in &container.children {
                collect_state_keys(child, keys);
            }
        }
        UiNodeKind::Split(split) => {
            for child in &split.children {
                collect_state_keys(child, keys);
            }
        }
        UiNodeKind::Text(text) => record_state_key(&text.value, keys),
        UiNodeKind::Button(button) => record_state_key(&button.label, keys),
        UiNodeKind::Input(input) => {
            record_state_key(&input.value, keys);
            if let Some(placeholder) = &input.placeholder {
                record_state_key(placeholder, keys);
            }
        }
        UiNodeKind::List(list) => {
            record_state_key(&list.items, keys);
            collect_state_keys(&list.item, keys);
        }
        UiNodeKind::Tree(tree) => {
            record_state_key(&tree.items, keys);
            collect_state_keys(&tree.item, keys);
        }
        UiNodeKind::Form(form) => {
            for child in &form.children {
                collect_state_keys(child, keys);
            }
        }
        UiNodeKind::Scroll(scroll) => collect_state_keys(&scroll.child, keys),
        UiNodeKind::Separator(_) => {}
    }
}

fn record_state_key(binding: &UiBinding, keys: &mut BTreeSet<String>) {
    if let UiBinding::State { key } = binding {
        keys.insert(key.clone());
    }
}

fn check_item_keys(
    node: &UiNode,
    item: Option<&UiItem>,
    state: &UiState,
    missing: &mut Vec<String>,
) {
    if let Some(binding) = &node.visible {
        check_item_binding(binding, item, state, missing);
    }
    match &node.kind {
        UiNodeKind::Column(container) | UiNodeKind::Row(container) => {
            for child in &container.children {
                check_item_keys(child, item, state, missing);
            }
        }
        UiNodeKind::Split(split) => {
            for child in &split.children {
                check_item_keys(child, item, state, missing);
            }
        }
        UiNodeKind::Text(text) => check_item_binding(&text.value, item, state, missing),
        UiNodeKind::Button(button) => check_item_binding(&button.label, item, state, missing),
        UiNodeKind::Input(input) => {
            check_item_binding(&input.value, item, state, missing);
            if let Some(placeholder) = &input.placeholder {
                check_item_binding(placeholder, item, state, missing);
            }
        }
        UiNodeKind::List(list) => {
            check_item_binding(&list.items, item, state, missing);
            for entry in list_entries(&list.items, item, state) {
                check_item_keys(&list.item, Some(entry), state, missing);
            }
        }
        UiNodeKind::Tree(tree) => {
            check_item_binding(&tree.items, item, state, missing);
            for entry in list_entries(&tree.items, item, state) {
                check_item_keys(&tree.item, Some(entry), state, missing);
            }
        }
        UiNodeKind::Form(form) => {
            for child in &form.children {
                check_item_keys(child, item, state, missing);
            }
        }
        UiNodeKind::Scroll(scroll) => check_item_keys(&scroll.child, item, state, missing),
        UiNodeKind::Separator(_) => {}
    }
}

fn check_item_binding(
    binding: &UiBinding,
    item: Option<&UiItem>,
    state: &UiState,
    missing: &mut Vec<String>,
) {
    match binding {
        UiBinding::Literal { .. } => {}
        UiBinding::State { key } if state.get(key).is_none() => {
            missing.push(format!("state:{key}"));
        }
        UiBinding::Item { key } if item.and_then(|entry| entry.get(key)).is_none() => {
            missing.push(format!("item:{key}"));
        }
        UiBinding::State { .. } | UiBinding::Item { .. } => {}
    }
}

fn list_entries<'a>(
    binding: &'a UiBinding,
    item: Option<&'a UiItem>,
    state: &'a UiState,
) -> &'a [UiItem] {
    match binding {
        UiBinding::Literal {
            value: UiValue::Items(items),
        } => items,
        UiBinding::State { key } => state.get(key).and_then(UiValue::items).unwrap_or(&[]),
        UiBinding::Item { key } => item
            .and_then(|entry| entry.get(key))
            .and_then(UiValue::items)
            .unwrap_or(&[]),
        _ => &[],
    }
}

#[test]
fn tree_bindings_are_supplied_by_panel_state() {
    let panel = ProcessPanelState {
        snapshot: snapshot(),
        ..Default::default()
    };
    let state = panel_state(&panel);
    let tree = panel_tree();
    let mut keys = BTreeSet::new();
    collect_state_keys(&tree.root, &mut keys);
    for key in keys {
        assert!(state.get(&key).is_some(), "state key is missing: {key}");
    }
    let mut missing = Vec::new();
    check_item_keys(&tree.root, None, &state, &mut missing);
    assert!(missing.is_empty(), "item keys are missing: {missing:?}");
}

struct TestHost;

impl ProcessConnection for TestHost {
    fn snapshot(&self, _: &WorkspaceId) -> Result<ProcessSnapshot, ProcessError> {
        Ok(ProcessSnapshot {
            sampled_at_ms: 0,
            roots: Vec::new(),
        })
    }

    fn terminate(&self, _: &WorkspaceId, _: &ProcessRootId) -> Result<(), ProcessError> {
        Ok(())
    }
}

fn draw(visual: &mut gpui::VisualTestContext) {
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
}

fn test_feature(configure: impl FnOnce(&mut ResourceManagerFeature)) -> ResourceManagerFeature {
    let session = ProcessSession::new(Arc::new(TestHost), None);
    let mut feature =
        ResourceManagerFeature::new(ClientWorker::new(ProcessWorker::new(session, None)), None);
    configure(&mut feature);
    feature
}

#[gpui::test]
fn mounted_panel_covers_empty_pending_and_row_gaps(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| ui_kit::theme::init(&types::extension_ui::ThemeId::new("lapis.dark"), None, cx));

    let (_, empty) = cx.add_window_view(|_, _| test_feature(|_| {}));
    draw(empty);
    assert!(
        empty.debug_bounds("lapis.core.resources.empty").is_some(),
        "empty state must be visible when there are no roots"
    );

    let (feature, visual) =
        cx.add_window_view(|_, _| test_feature(|feature| feature.state.snapshot = snapshot()));
    draw(visual);
    assert!(visual.debug_bounds("lapis.core.resources.empty").is_none());
    let card = visual
        .debug_bounds("process-10/lapis.core.resources.root-card")
        .expect("root card must be drawn");
    let origin = visual
        .debug_bounds("process-10/lapis.core.resources.root-origin")
        .expect("origin heading must be drawn");
    let child = visual
        .debug_bounds("11/0/lapis.core.resources.child-text")
        .expect("child row must be drawn");
    assert!(
        card.origin.y - (origin.origin.y + origin.size.height) >= gpui::px(3.0),
        "origin heading and root card must keep spacing"
    );
    assert!(
        child.origin.y - (card.origin.y + card.size.height) >= gpui::px(3.0),
        "root card and child rows must keep spacing"
    );
    assert!(
        visual
            .debug_bounds("process-10/lapis.core.resources.root-pending")
            .is_none(),
        "pending actions must stay hidden until termination is requested"
    );

    feature.update(visual, |feature, cx| {
        feature
            .state
            .begin_termination(ProcessRootId::try_new("process-10").unwrap());
        cx.notify();
    });
    draw(visual);
    assert!(
        visual
            .debug_bounds("process-10/lapis.core.resources.root-pending")
            .is_some(),
        "pending confirmation UI must appear after a terminate request"
    );
}
