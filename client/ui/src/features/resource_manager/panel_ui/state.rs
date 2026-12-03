//! Resource Manager のパネル状態を宣言ツリーのキーへ写す。

use std::sync::OnceLock;

use protocol_types::extension_ui::{
    MAX_PANEL_UI_NODES, MAX_PANEL_UI_ROWS, UiItem, UiNode, UiNodeKind, UiState, UiValue,
};
use protocol_types::process::{ProcessOrigin, ProcessRoot, ProcessSnapshot, ProcessState};

use super::{ProcessPanelState, id, kind_label, panel_tree};
use crate::features::resource_manager::format_memory;

/// 現在のスナップショットと操作状態を、宣言ツリーが参照するキーへ写す。
///
/// 描画器のノード・行予算に収まるよう、root と子プロセスをここで切り詰める。
/// 切った分は `processes.truncated` で「N more」として表示する。
pub(crate) fn panel_state(panel: &ProcessPanelState) -> UiState {
    let mut state = UiState::new();
    let sampled = panel.snapshot.roots.len();
    state.text("processes.count", format!("{sampled} owned roots"));
    let (refresh, terminate) = panel.status_lines();
    state.boolean("processes.refresh.show", refresh.is_some());
    state.text("processes.refresh", refresh.unwrap_or_default());
    state.boolean("processes.terminate.show", terminate.is_some());
    state.text(
        "processes.terminate",
        terminate
            .map(|error| format!("Termination failed: {error}"))
            .unwrap_or_default(),
    );
    state.boolean("processes.empty", panel.snapshot.roots.is_empty());
    state.text(
        "processes.empty-label",
        "No managed processes. Terminal and task usage appears here while they run.",
    );

    let roots = ordered_roots(&panel.snapshot);
    let costs = template_costs();
    let budget = MAX_PANEL_UI_NODES.saturating_sub(costs.fixed);
    let root_base = costs.root_base.max(1);
    let root_limit = roots.len().min(MAX_PANEL_UI_ROWS).min(budget / root_base);
    let mut remaining = budget.saturating_sub(root_limit * root_base);
    let child_cost = costs.child.max(1);

    let mut omitted = roots.len().saturating_sub(root_limit);
    let mut child_limits = Vec::with_capacity(root_limit);
    for root in roots.iter().take(root_limit) {
        let children = child_count(root);
        let take = children.min(MAX_PANEL_UI_ROWS).min(remaining / child_cost);
        omitted += children.saturating_sub(take);
        remaining = remaining.saturating_sub(take * child_cost);
        child_limits.push(take);
    }

    let mut items = Vec::with_capacity(root_limit);
    for (index, root) in roots.iter().take(root_limit).enumerate() {
        let show_origin = index == 0 || roots[index - 1].origin != root.origin;
        items.push(root_item_state(
            root,
            panel,
            show_origin,
            child_limits[index],
        ));
    }
    state.items("processes.items", items);
    state.boolean("processes.truncated", omitted > 0);
    state.text(
        "processes.truncated-label",
        if omitted > 0 {
            format!("{omitted} more processes not shown")
        } else {
            String::new()
        },
    );
    state
}

struct TemplateCosts {
    /// root 行以外で常に描画されるノード数。
    fixed: usize,
    /// root 1 件の基本ノード数（子テンプレートを除く）。
    root_base: usize,
    /// 子 1 件あたりのノード数。
    child: usize,
}

fn template_costs() -> &'static TemplateCosts {
    static COSTS: OnceLock<TemplateCosts> = OnceLock::new();
    COSTS.get_or_init(|| {
        let tree = panel_tree();
        let rows = find_node(&tree.root, &id("rows")).expect("rows list must exist");
        let UiNodeKind::List(rows) = &rows.kind else {
            panic!("rows must be a list");
        };
        let root = rows.item.as_ref();
        let children = find_node(root, &id("root-children")).expect("child tree must exist");
        let UiNodeKind::Tree(children) = &children.kind else {
            panic!("root children must be a tree");
        };
        let root_template = template_nodes(root);
        let child_template = template_nodes(&children.item);
        TemplateCosts {
            fixed: template_nodes(&tree.root).saturating_sub(root_template),
            root_base: root_template.saturating_sub(child_template),
            child: child_template,
        }
    })
}

fn template_nodes(node: &UiNode) -> usize {
    1 + match &node.kind {
        UiNodeKind::Column(container) | UiNodeKind::Row(container) => {
            container.children.iter().map(template_nodes).sum()
        }
        UiNodeKind::Split(split) => split.children.iter().map(template_nodes).sum(),
        UiNodeKind::Form(form) => form.children.iter().map(template_nodes).sum(),
        UiNodeKind::List(list) => template_nodes(&list.item),
        UiNodeKind::Tree(tree) => template_nodes(&tree.item),
        UiNodeKind::Scroll(scroll) => template_nodes(&scroll.child),
        UiNodeKind::Text(_)
        | UiNodeKind::Button(_)
        | UiNodeKind::Input(_)
        | UiNodeKind::Separator(_) => 0,
    }
}

fn find_node<'a>(node: &'a UiNode, target: &str) -> Option<&'a UiNode> {
    if node.id.as_str() == target {
        return Some(node);
    }
    match &node.kind {
        UiNodeKind::Column(container) | UiNodeKind::Row(container) => container
            .children
            .iter()
            .find_map(|child| find_node(child, target)),
        UiNodeKind::Split(split) => split
            .children
            .iter()
            .find_map(|child| find_node(child, target)),
        UiNodeKind::Form(form) => form
            .children
            .iter()
            .find_map(|child| find_node(child, target)),
        UiNodeKind::List(list) => find_node(&list.item, target),
        UiNodeKind::Tree(tree) => find_node(&tree.item, target),
        UiNodeKind::Scroll(scroll) => find_node(&scroll.child, target),
        UiNodeKind::Text(_)
        | UiNodeKind::Button(_)
        | UiNodeKind::Input(_)
        | UiNodeKind::Separator(_) => None,
    }
}

fn ordered_roots(snapshot: &ProcessSnapshot) -> Vec<&ProcessRoot> {
    [ProcessOrigin::Host, ProcessOrigin::Desktop]
        .into_iter()
        .flat_map(|origin| origin_roots(snapshot, origin))
        .collect()
}

fn child_count(root: &ProcessRoot) -> usize {
    root.nodes
        .iter()
        .filter(|node| node.pid != root.pid)
        .count()
}

fn origin_roots(snapshot: &ProcessSnapshot, origin: ProcessOrigin) -> Vec<&ProcessRoot> {
    snapshot
        .roots
        .iter()
        .filter(|root| root.origin == origin)
        .collect()
}

fn origin_label(origin: ProcessOrigin) -> &'static str {
    match origin {
        ProcessOrigin::Host => "Host",
        ProcessOrigin::Desktop => "Desktop",
    }
}

fn root_item_state(
    root: &ProcessRoot,
    panel: &ProcessPanelState,
    show_origin: bool,
    child_limit: usize,
) -> UiItem {
    let pending = panel.pending_terminate.as_ref() == Some(&root.root_id);
    let mut item = UiItem::new(root.root_id.as_str())
        .with(
            "origin",
            UiValue::Text(origin_label(root.origin).to_owned()),
        )
        .with("show_origin", UiValue::Bool(show_origin))
        .with("label", UiValue::Text(root.label.clone()))
        .with("kind", UiValue::Text(kind_label(root.kind).to_owned()))
        .with(
            "state",
            UiValue::Text(
                match root.state {
                    ProcessState::Running => "running",
                    ProcessState::Exited => "exited",
                }
                .to_owned(),
            ),
        )
        .with("pid", UiValue::Text(format!("PID {}", root.pid)))
        .with("owner", UiValue::Text(owner_label(root)))
        .with(
            "cpu",
            UiValue::Text(format!("CPU {:.1}%", root.cpu_percent())),
        )
        .with(
            "memory",
            UiValue::Text(format!("MEM {}", format_memory(root.memory_bytes))),
        )
        .with("show_terminate", UiValue::Bool(root.terminable && !pending))
        .with("pending", UiValue::Bool(pending));
    let children = root
        .nodes
        .iter()
        .filter(|node| node.pid != root.pid)
        .enumerate()
        .take(child_limit)
        .map(|(index, node)| {
            UiItem::new(format!("{}/{index}", node.pid))
                .with(
                    "text",
                    UiValue::Text(format!("{} (PID {})", node.name, node.pid)),
                )
                .with(
                    "cpu",
                    UiValue::Text(format!("CPU {:.1}%", node.cpu_percent())),
                )
                .with(
                    "memory",
                    UiValue::Text(format!("MEM {}", format_memory(node.memory_bytes))),
                )
                .with("exited", UiValue::Bool(root.state == ProcessState::Exited))
                .with("depth", UiValue::Number(f64::from(node.depth)))
        })
        .collect();
    item = item.with("children", UiValue::Items(children));
    item
}

fn owner_label(root: &ProcessRoot) -> String {
    match &root.owner.id {
        Some(id) => format!("{}: {id}", kind_label(root.owner.kind)),
        None => kind_label(root.owner.kind).to_owned(),
    }
}
