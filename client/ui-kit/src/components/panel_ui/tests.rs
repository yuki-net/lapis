use protocol_types::extension_ui::{
    PanelUi, ScrollAxis, UiAction, UiAxis, UiBinding, UiBox, UiButton, UiForm, UiInput, UiItem,
    UiList, UiNode, UiNodeKind, UiScroll, UiSeparator, UiSplit, UiState, UiText, UiTree, UiValue,
};

use super::panel_ui;

fn text(id: &str, value: impl Into<String>) -> UiNode {
    UiNode::new(
        id,
        UiNodeKind::Text(UiText {
            value: UiBinding::text(value),
            ..Default::default()
        }),
    )
}

fn state() -> UiState {
    let mut state = UiState::new();
    state.text("title", "Resources");
    state.boolean("has_rows", true);
    state.items(
        "rows",
        vec![
            UiItem::new("row-1")
                .with("label", UiValue::Text("one".into()))
                .with("depth", UiValue::Number(1.0)),
            UiItem::new("row-2")
                .with("label", UiValue::Text("two".into()))
                .with("depth", UiValue::Number(2.0)),
        ],
    );
    state
}

fn tree(owner: &str) -> PanelUi {
    let actions = owner.to_owned();
    PanelUi::new(UiNode::new(
        format!("{owner}.panel"),
        UiNodeKind::Column(UiBox {
            gap: 4.0,
            children: vec![
                text(&format!("{owner}.title"), "Resources"),
                UiNode::new(
                    format!("{owner}.title-state"),
                    UiNodeKind::Text(UiText {
                        value: UiBinding::state("title"),
                        ..Default::default()
                    }),
                ),
                UiNode::new(
                    format!("{owner}.refresh"),
                    UiNodeKind::Button(UiButton {
                        label: UiBinding::text("Refresh"),
                        action: UiAction::new(format!("{actions}.refresh")),
                        primary: true,
                    }),
                ),
                UiNode::new(
                    format!("{owner}.field"),
                    UiNodeKind::Input(UiInput {
                        value: UiBinding::state("title"),
                        placeholder: Some(UiBinding::text("name")),
                        action: Some(UiAction::new(format!("{actions}.focus"))),
                    }),
                ),
                UiNode::new(
                    format!("{owner}.rows"),
                    UiNodeKind::List(UiList {
                        items: UiBinding::state("rows"),
                        item: Box::new(UiNode::new(
                            format!("{owner}.row"),
                            UiNodeKind::Row(UiBox {
                                gap: 2.0,
                                children: vec![UiNode::new(
                                    format!("{owner}.row-label"),
                                    UiNodeKind::Text(UiText {
                                        value: UiBinding::item("label"),
                                        ..Default::default()
                                    }),
                                )],
                                ..Default::default()
                            }),
                        )),
                        gap: 1.0,
                    }),
                ),
                UiNode::new(
                    format!("{owner}.tree"),
                    UiNodeKind::Tree(UiTree {
                        items: UiBinding::state("rows"),
                        item: Box::new(UiNode::new(
                            format!("{owner}.tree-label"),
                            UiNodeKind::Text(UiText {
                                value: UiBinding::item("label"),
                                ..Default::default()
                            }),
                        )),
                        gap: 1.0,
                        indent: 12.0,
                    }),
                ),
                UiNode::new(
                    format!("{owner}.form"),
                    UiNodeKind::Form(UiForm {
                        gap: 2.0,
                        children: vec![text(&format!("{owner}.form-label"), "Label")],
                    }),
                ),
                UiNode::new(
                    format!("{owner}.split"),
                    UiNodeKind::Split(UiSplit {
                        direction: UiAxis::Horizontal,
                        children: vec![
                            text(&format!("{owner}.left"), "left"),
                            text(&format!("{owner}.right"), "right"),
                        ],
                    }),
                ),
                UiNode::new(
                    format!("{owner}.scroll"),
                    UiNodeKind::Scroll(UiScroll {
                        axis: ScrollAxis::Vertical,
                        child: Box::new(text(&format!("{owner}.scroll-text"), "scroll")),
                    }),
                ),
                UiNode::new(
                    format!("{owner}.separator"),
                    UiNodeKind::Separator(UiSeparator { spacing: 4.0 }),
                ),
            ],
            ..Default::default()
        }),
    ))
}

#[gpui::test]
fn builtin_declarations_render_through_the_shared_renderer(test_cx: &mut gpui::TestAppContext) {
    test_cx.update(|cx| {
        crate::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
        let ui = tree("snowfairy.core");
        ui.validate(protocol_types::extension_ui::CORE_OWNER)
            .unwrap();
        let _ = panel_ui(&ui, &state(), |_, _, _| {}, cx);
    });
}

#[gpui::test]
fn extension_declarations_render_without_builtin_state(test_cx: &mut gpui::TestAppContext) {
    test_cx.update(|cx| {
        crate::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
        let ui = tree("dev.example.one");
        ui.validate("dev.example.one").unwrap();
        let state = UiState::new();
        let _ = panel_ui(&ui, &state, |_, _, _| {}, cx);
    });
}

struct ScrollColumn {
    ui: PanelUi,
    state: UiState,
}

impl gpui::Render for ScrollColumn {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        panel_ui(&self.ui, &self.state, |_, _, _| {}, cx)
    }
}

#[gpui::test]
fn scroll_in_a_column_keeps_its_sibling_and_stays_bounded(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        crate::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let ui = PanelUi::new(UiNode::new(
        "snowfairy.core.scroll-column",
        UiNodeKind::Column(UiBox {
            gap: 4.0,
            children: vec![
                text("snowfairy.core.heading", "Heading"),
                UiNode::new(
                    "snowfairy.core.body",
                    UiNodeKind::Scroll(UiScroll {
                        axis: ScrollAxis::Vertical,
                        child: Box::new(text("snowfairy.core.body-text", "Body")),
                    }),
                ),
            ],
            ..Default::default()
        }),
    ));
    let (_, visual) = cx.add_window_view(|_, _| ScrollColumn {
        ui,
        state: UiState::new(),
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    let heading = visual
        .debug_bounds("snowfairy.core.heading")
        .expect("heading must be drawn");
    let body = visual
        .debug_bounds("snowfairy.core.body")
        .expect("scroll body must be drawn");
    let window_height = visual.update(|window, _| window.bounds().size.height);
    assert!(
        body.origin.y >= heading.origin.y + heading.size.height - gpui::px(1.0),
        "scroll must stay below its sibling"
    );
    assert!(
        body.size.height < window_height,
        "scroll must take the remaining height instead of the whole column"
    );
}
