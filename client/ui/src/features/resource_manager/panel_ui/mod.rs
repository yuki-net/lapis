//! Resource Manager のパネル中身を宣言ツリーへ移したもの。
//!
//! 表示要素の構造は [`panel_tree`] に固定し、件数・行・状態メッセージは
//! [`panel_state`] がキーで供給する。操作はノード ID とアクション名で
//! [`super::ResourceManagerFeature::on_panel_action`] へ戻る。

use std::sync::OnceLock;

use types::extension_ui::{
    CORE_OWNER, PanelUi, UiAction, UiBinding, UiBox, UiButton, UiFill, UiItem, UiJustify, UiList,
    UiNode, UiNodeKind, UiState, UiText, UiTone, UiTree, UiValue, UiWeight,
};
use types::process::{ProcessOrigin, ProcessRoot, ProcessSnapshot, ProcessState};

use super::{ProcessPanelState, kind_label};

pub(super) const PANEL_ID: &str = "lapis.core.resources.panel";
pub(super) const REFRESH: &str = "lapis.core.resources.refresh";
pub(super) const TERMINATE_REQUEST: &str = "lapis.core.resources.terminate.request";
pub(super) const TERMINATE_CONFIRM: &str = "lapis.core.resources.terminate.confirm";
pub(super) const TERMINATE_CANCEL: &str = "lapis.core.resources.terminate.cancel";

fn id(suffix: &str) -> String {
    format!("lapis.core.resources.{suffix}")
}

fn text(
    suffix: &str,
    value: UiBinding,
    tone: UiTone,
    weight: UiWeight,
    size: f32,
    margin_top: f32,
) -> UiNode {
    UiNode::new(
        id(suffix),
        UiNodeKind::Text(UiText {
            value,
            tone,
            weight,
            size: Some(size),
            margin_top,
        }),
    )
}

fn label(suffix: &str, value: &str, tone: UiTone, weight: UiWeight, size: f32) -> UiNode {
    text(suffix, UiBinding::text(value), tone, weight, size, 0.0)
}

fn button(suffix: &str, action: &str, label: &str, primary: bool) -> UiNode {
    UiNode::new(
        id(suffix),
        UiNodeKind::Button(UiButton {
            label: UiBinding::text(label),
            action: UiAction::new(action),
            primary,
        }),
    )
}

fn container(suffix: &str, gap: f32, children: Vec<UiNode>) -> UiNode {
    UiNode::new(
        id(suffix),
        UiNodeKind::Column(UiBox {
            gap,
            children,
            ..Default::default()
        }),
    )
}

fn row(suffix: &str, gap: f32, children: Vec<UiNode>) -> UiNode {
    UiNode::new(
        id(suffix),
        UiNodeKind::Row(UiBox {
            gap,
            children,
            ..Default::default()
        }),
    )
}

fn panel_tree_inner() -> PanelUi {
    let header = UiNode::new(
        id("header"),
        UiNodeKind::Row(UiBox {
            gap: 8.0,
            justify: UiJustify::Between,
            children: vec![
                row(
                    "header-title",
                    8.0,
                    vec![
                        label(
                            "header-label",
                            "Processes",
                            UiTone::Primary,
                            UiWeight::Semibold,
                            12.0,
                        ),
                        text(
                            "header-count",
                            UiBinding::state("processes.count"),
                            UiTone::Secondary,
                            UiWeight::Normal,
                            12.0,
                            0.0,
                        ),
                    ],
                ),
                button("refresh", REFRESH, "Refresh", false),
            ],
            ..Default::default()
        }),
    );
    let description = label(
        "description",
        "Only processes spawned by Snowfairy and their descendants are shown.",
        UiTone::Secondary,
        UiWeight::Normal,
        11.0,
    );
    let refresh_status = text(
        "refresh-status",
        UiBinding::state("processes.refresh"),
        UiTone::Danger,
        UiWeight::Normal,
        12.0,
        0.0,
    )
    .visible(UiBinding::state("processes.refresh.show"));
    let terminate_status = text(
        "terminate-status",
        UiBinding::state("processes.terminate"),
        UiTone::Danger,
        UiWeight::Normal,
        12.0,
        0.0,
    )
    .visible(UiBinding::state("processes.terminate.show"));
    let empty = text(
        "empty",
        UiBinding::state("processes.empty-label"),
        UiTone::Secondary,
        UiWeight::Normal,
        12.0,
        0.0,
    )
    .visible(UiBinding::state("processes.empty"));
    let rows = UiNode::new(
        id("rows"),
        UiNodeKind::List(UiList {
            items: UiBinding::state("processes.items"),
            item: Box::new(root_item()),
            gap: 4.0,
        }),
    );
    PanelUi::new(UiNode::new(
        PANEL_ID,
        UiNodeKind::Column(UiBox {
            gap: 4.0,
            padding_top: 8.0,
            padding_bottom: 8.0,
            children: vec![
                header,
                description,
                refresh_status,
                terminate_status,
                empty,
                rows,
            ],
            ..Default::default()
        }),
    ))
}

fn root_item() -> UiNode {
    let header = row(
        "root-header",
        8.0,
        vec![
            text(
                "root-label",
                UiBinding::item("label"),
                UiTone::Primary,
                UiWeight::Semibold,
                12.0,
                0.0,
            ),
            text(
                "root-kind",
                UiBinding::item("kind"),
                UiTone::Secondary,
                UiWeight::Normal,
                10.0,
                0.0,
            ),
            text(
                "root-state",
                UiBinding::item("state"),
                UiTone::Secondary,
                UiWeight::Normal,
                10.0,
                0.0,
            ),
            text(
                "root-pid",
                UiBinding::item("pid"),
                UiTone::Secondary,
                UiWeight::Normal,
                10.0,
                0.0,
            ),
            text(
                "root-owner",
                UiBinding::item("owner"),
                UiTone::Secondary,
                UiWeight::Normal,
                10.0,
                0.0,
            ),
        ],
    );
    let pending_actions = row(
        "root-pending",
        4.0,
        vec![
            button(
                "terminate-confirm",
                TERMINATE_CONFIRM,
                "Terminate tree",
                true,
            ),
            button("terminate-cancel", TERMINATE_CANCEL, "Cancel", false),
        ],
    )
    .visible(UiBinding::item("pending"));
    let stats = row(
        "root-stats",
        12.0,
        vec![
            text(
                "root-cpu",
                UiBinding::item("cpu"),
                UiTone::Secondary,
                UiWeight::Normal,
                11.0,
                0.0,
            ),
            text(
                "root-memory",
                UiBinding::item("memory"),
                UiTone::Secondary,
                UiWeight::Normal,
                11.0,
                0.0,
            ),
            button("terminate", TERMINATE_REQUEST, "Terminate", false)
                .visible(UiBinding::item("show_terminate")),
            pending_actions,
        ],
    );
    let warning = label(
        "root-warning",
        "This terminates the owned process tree, including child processes.",
        UiTone::Danger,
        UiWeight::Normal,
        11.0,
    )
    .visible(UiBinding::item("pending"));
    let card = UiNode::new(
        id("root-card"),
        UiNodeKind::Column(UiBox {
            gap: 4.0,
            padding: 8.0,
            fill: Some(UiFill::Card),
            children: vec![header, stats, warning],
            ..Default::default()
        }),
    );
    let origin = text(
        "root-origin",
        UiBinding::item("origin"),
        UiTone::Secondary,
        UiWeight::Semibold,
        11.0,
        8.0,
    )
    .visible(UiBinding::item("show_origin"));
    let children = UiNode::new(
        id("root-children"),
        UiNodeKind::Tree(UiTree {
            items: UiBinding::item("children"),
            item: Box::new(child_item()),
            gap: 4.0,
            indent: 12.0,
        }),
    );
    container("root-group", 4.0, vec![origin, card, children])
}

fn child_item() -> UiNode {
    row(
        "root-child",
        12.0,
        vec![
            text(
                "child-text",
                UiBinding::item("text"),
                UiTone::Secondary,
                UiWeight::Normal,
                11.0,
                0.0,
            ),
            text(
                "child-cpu",
                UiBinding::item("cpu"),
                UiTone::Secondary,
                UiWeight::Normal,
                11.0,
                0.0,
            ),
            text(
                "child-memory",
                UiBinding::item("memory"),
                UiTone::Secondary,
                UiWeight::Normal,
                11.0,
                0.0,
            ),
            text(
                "child-exited",
                UiBinding::text("exited"),
                UiTone::Secondary,
                UiWeight::Normal,
                11.0,
                0.0,
            )
            .visible(UiBinding::item("exited")),
        ],
    )
}

pub(super) fn panel_tree() -> &'static PanelUi {
    static TREE: OnceLock<PanelUi> = OnceLock::new();
    TREE.get_or_init(|| {
        let tree = panel_tree_inner();
        tree.validate(CORE_OWNER)
            .expect("Resource Manager の宣言ツリーは起動時に検証済みである必要がある");
        tree
    })
}

/// 現在のスナップショットと操作状態を、宣言ツリーが参照するキーへ写す。
pub(super) fn panel_state(panel: &ProcessPanelState) -> UiState {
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
    let mut roots = Vec::new();
    for origin in [ProcessOrigin::Host, ProcessOrigin::Desktop] {
        for (index, root) in origin_roots(&panel.snapshot, origin)
            .into_iter()
            .enumerate()
        {
            roots.push(root_item_state(root, panel, index == 0));
        }
    }
    state.items("processes.items", roots);
    state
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

fn root_item_state(root: &ProcessRoot, panel: &ProcessPanelState, show_origin: bool) -> UiItem {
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
            UiValue::Text(format!("MEM {}", super::format_memory(root.memory_bytes))),
        )
        .with("show_terminate", UiValue::Bool(root.terminable && !pending))
        .with("pending", UiValue::Bool(pending));
    let children = root
        .nodes
        .iter()
        .filter(|node| node.pid != root.pid)
        .enumerate()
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
                    UiValue::Text(format!("MEM {}", super::format_memory(node.memory_bytes))),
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

#[cfg(test)]
mod tests;
