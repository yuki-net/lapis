//! Resource Manager のパネル中身を宣言ツリーへ移したもの。
//!
//! 表示要素の構造は [`panel_tree`] に固定し、件数・行・状態メッセージは
//! [`panel_state`] がキーで供給する。操作はノード ID とアクション名で
//! [`super::ResourceManagerFeature::on_panel_action`] へ戻る。

use std::sync::OnceLock;

use protocol_types::extension_ui::{
    CORE_OWNER, PanelUi, UiAction, UiBinding, UiBox, UiButton, UiFill, UiJustify, UiList, UiNode,
    UiNodeKind, UiText, UiTone, UiTree, UiWeight,
};

use super::{ProcessPanelState, kind_label};

pub(super) const PANEL_ID: &str = "snowfairy.core.resources.panel";
pub(super) const REFRESH: &str = "snowfairy.core.resources.refresh";
pub(super) const TERMINATE_REQUEST: &str = "snowfairy.core.resources.terminate.request";
pub(super) const TERMINATE_CONFIRM: &str = "snowfairy.core.resources.terminate.confirm";
pub(super) const TERMINATE_CANCEL: &str = "snowfairy.core.resources.terminate.cancel";

fn id(suffix: &str) -> String {
    format!("snowfairy.core.resources.{suffix}")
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
    let truncated = text(
        "truncated",
        UiBinding::state("processes.truncated-label"),
        UiTone::Secondary,
        UiWeight::Normal,
        11.0,
        4.0,
    )
    .visible(UiBinding::state("processes.truncated"));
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
                truncated,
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

mod state;

pub(super) use state::panel_state;
#[cfg(test)]
mod tests;
