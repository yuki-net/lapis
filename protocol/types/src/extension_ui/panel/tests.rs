use super::*;
use crate::extension_ui::CORE_OWNER;

fn text(id: &str, value: &str) -> UiNode {
    UiNode::new(
        id,
        UiNodeKind::Text(UiText {
            value: UiBinding::text(value),
            tone: UiTone::Primary,
            weight: UiWeight::Normal,
            size: None,
            margin_top: 0.0,
        }),
    )
}

fn button(id: &str, owner: &str, action: &str) -> UiNode {
    UiNode::new(
        id,
        UiNodeKind::Button(UiButton {
            label: UiBinding::text("Run"),
            action: UiAction::new(format!("{owner}.{action}")),
            primary: false,
        }),
    )
}

fn sample(owner: &str) -> PanelUi {
    PanelUi::new(UiNode::new(
        format!("{owner}.panel"),
        UiNodeKind::Column(UiBox {
            gap: 4.0,
            children: vec![
                text(&format!("{owner}.title"), "Resources"),
                UiNode::new(
                    format!("{owner}.refresh"),
                    UiNodeKind::Button(UiButton {
                        label: UiBinding::text("Refresh"),
                        action: UiAction::new(format!("{owner}.refresh")),
                        primary: false,
                    }),
                ),
                UiNode::new(
                    format!("{owner}.rows"),
                    UiNodeKind::List(UiList {
                        items: UiBinding::state("rows"),
                        item: Box::new(text(&format!("{owner}.row-label"), "item")),
                        gap: 2.0,
                    }),
                ),
            ],
            ..Default::default()
        }),
    ))
}

#[test]
fn declarations_round_trip_through_json() {
    let panel = sample("dev.example.one");
    let json = serde_json::to_string(&panel).unwrap();
    let decoded: PanelUi = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, panel);
    assert!(json.contains("\"kind\":\"column\""));
    assert!(json.contains("\"source\":\"state\""));
}

#[test]
fn external_declarations_stay_in_their_owner_namespace() {
    assert!(
        sample("dev.example.one")
            .validate("dev.example.one")
            .is_ok()
    );
    assert!(
        sample("dev.example.one")
            .validate("dev.example.two")
            .is_err()
    );

    let mut foreign_action = sample("dev.example.one");
    let UiNodeKind::Column(container) = &mut foreign_action.root.kind else {
        panic!("root must be a column");
    };
    let UiNodeKind::Button(button) = &mut container.children[1].kind else {
        panic!("second child must be a button");
    };
    button.action = UiAction::new("lapis.core.run");
    assert!(foreign_action.validate("dev.example.one").is_err());
}

#[test]
fn core_declarations_use_the_shared_schema_without_a_namespace_prefix() {
    let panel = sample("lapis.core");
    assert!(panel.validate(CORE_OWNER).is_ok());
}

#[test]
fn duplicate_node_ids_are_rejected() {
    let mut panel = sample("dev.example.one");
    let UiNodeKind::Column(container) = &mut panel.root.kind else {
        panic!("root must be a column");
    };
    container
        .children
        .push(text("dev.example.one.title", "Again"));
    assert!(panel.validate("dev.example.one").is_err());
}

#[test]
fn unsupported_schema_and_empty_labels_are_rejected() {
    let mut panel = sample("dev.example.one");
    panel.schema = 2;
    assert!(panel.validate("dev.example.one").is_err());

    let mut panel = sample("dev.example.one");
    let UiNodeKind::Column(container) = &mut panel.root.kind else {
        panic!("root must be a column");
    };
    container.children[0] = text("dev.example.one.title", "   ");
    assert!(panel.validate("dev.example.one").is_err());
}

#[test]
fn nesting_limit_and_split_child_count_are_enforced() {
    let owner = "dev.example.one";
    let mut node = text(&format!("{owner}.leaf"), "leaf");
    for index in (0..MAX_PANEL_UI_DEPTH + 2).rev() {
        node = UiNode::new(
            format!("{owner}.wrap-{index}"),
            UiNodeKind::Column(UiBox {
                children: vec![node],
                ..Default::default()
            }),
        );
    }
    let panel = PanelUi::new(node);
    assert!(panel.validate(owner).is_err());

    let split = PanelUi::new(UiNode::new(
        format!("{owner}.split"),
        UiNodeKind::Split(UiSplit {
            direction: UiAxis::Horizontal,
            children: vec![text(&format!("{owner}.only"), "only")],
        }),
    ));
    assert!(split.validate(owner).is_err());
}

#[test]
fn input_may_start_empty_but_labels_may_not() {
    let owner = "dev.example.one";
    let input = UiNode::new(
        format!("{owner}.input"),
        UiNodeKind::Input(UiInput {
            value: UiBinding::text(""),
            placeholder: Some(UiBinding::text("name")),
            action: Some(UiAction::new(format!("{owner}.focus"))),
        }),
    );
    assert!(PanelUi::new(input).validate(owner).is_ok());

    let button = UiNode::new(
        format!("{owner}.button"),
        UiNodeKind::Button(UiButton {
            label: UiBinding::text(""),
            action: UiAction::new(format!("{owner}.run")),
            primary: false,
        }),
    );
    assert!(PanelUi::new(button).validate(owner).is_err());
}

#[test]
fn depth_limit_is_exclusive_and_numeric_ranges_are_validated() {
    let owner = "dev.example.one";
    let mut node = text(&format!("{owner}.leaf"), "leaf");
    for index in (0..MAX_PANEL_UI_DEPTH - 1).rev() {
        node = UiNode::new(
            format!("{owner}.allowed-{index}"),
            UiNodeKind::Column(UiBox {
                children: vec![node],
                ..Default::default()
            }),
        );
    }
    assert!(PanelUi::new(node).validate(owner).is_ok());

    let mut node = text(&format!("{owner}.leaf"), "leaf");
    for index in (0..MAX_PANEL_UI_DEPTH).rev() {
        node = UiNode::new(
            format!("{owner}.too-deep-{index}"),
            UiNodeKind::Column(UiBox {
                children: vec![node],
                ..Default::default()
            }),
        );
    }
    assert!(PanelUi::new(node).validate(owner).is_err());

    let mut panel = sample(owner);
    let UiNodeKind::Column(container) = &mut panel.root.kind else {
        panic!("root must be a column");
    };
    let UiNodeKind::Text(text_node) = &mut container.children[0].kind else {
        panic!("first child must be text");
    };
    text_node.size = Some(-1.0);
    assert!(panel.validate(owner).is_err());
}

#[test]
fn list_bindings_and_actions_require_a_target() {
    let owner = "dev.example.one";
    let mut panel = sample(owner);
    let UiNodeKind::Column(container) = &mut panel.root.kind else {
        panic!("root must be a column");
    };
    let mut refresh = button(&format!("{owner}.refresh"), owner, "refresh");
    let UiNodeKind::Button(refresh_button) = &mut refresh.kind else {
        panic!("refresh must be a button");
    };
    refresh_button.action = UiAction::new("");
    container.children[1] = refresh;
    assert!(panel.validate(owner).is_err());

    assert!(
        PanelUi::new(button(&format!("{owner}.run"), owner, "run"))
            .validate(owner)
            .is_ok()
    );
}
