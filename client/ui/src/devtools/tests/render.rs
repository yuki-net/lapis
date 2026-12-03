use super::*;

#[gpui::test]
fn inspector_islands_keep_toolbar_inside_details(cx: &mut TestAppContext) {
    let target = setup(cx);
    let viewer = cx
        .update_window(target.into(), |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    cx.simulate_window_resize(viewer, gpui::size(px(640.), px(360.)));
    draw(target, cx);
    let pick_position = viewer
        .update(cx, |_, window, cx| {
            let inspection = Inspection::enable(window, cx);
            window.refresh();
            window.draw(cx).clear();
            let bounds = |id: &str| {
                inspection
                    .read(cx)
                    .element_tree()
                    .iter()
                    .find(|node| node.id.path.global_id.to_string().contains(id))
                    .unwrap_or_else(|| panic!("missing {id}"))
                    .bounds
            };
            let _title = bounds("inspector-title");
            let tab_bar = bounds("devtool-tab-bar");
            let tree = bounds("inspector-tree-island");
            let details = bounds("inspector-details-island");
            let header = bounds("inspector-details-header");
            assert!(details.contains(&header.origin));
            assert!(details.contains(&header.bottom_right()));
            let gap = client_ui_kit::tokens::spacing::GAP;
            assert_eq!(tree.origin.x, gap);
            // Tree is below the tab bar, not directly below the title
            assert!(tree.origin.y >= tab_bar.bottom());
            assert_eq!(details.origin.x, tree.right() + gap);
            assert_eq!(tree.origin.y, details.origin.y);
            assert_eq!(tree.bottom(), details.bottom());
            assert_eq!(details.right() + gap, window.viewport_size().width);
            for id in ["inspector-refresh", "inspector-pick"] {
                let button = bounds(id);
                assert!(header.contains(&button.origin));
                assert!(
                    header.contains(&button.bottom_right()),
                    "{id}: {button:?} outside {header:?}"
                );
                assert!(button.origin.y > tab_bar.bottom());
            }
            let pick = bounds("inspector-pick").center();
            Inspection::disable(window);
            pick
        })
        .unwrap();
    let engine = cx.read(|cx| {
        cx.global::<InspectorController>()
            .inspection_entity(target.window_id())
            .unwrap()
    });
    let mut visual = VisualTestContext::from_window(viewer, cx);
    visual.simulate_click(pick_position, Modifiers::none());
    engine.read_with(cx, |inspector, _| assert!(inspector.is_picking()));
    viewer
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn large_tree_renders_only_viewport_rows_and_reveals_selection(cx: &mut TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    cx.update(super::super::init);
    let target = cx.add_window(|_, _| LargeTarget);
    let viewer = cx
        .update_window(target.into(), |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    draw(target, cx);
    let engine = cx.read(|cx| {
        cx.global::<InspectorController>()
            .inspection_entity(target.window_id())
            .unwrap()
    });
    assert!(engine.read_with(cx, |inspector, _| inspector.element_tree().len()) >= 3000);
    // Viewer自体の描画済み要素を検査し、全3000行のUIを作っていないことを確認する。
    let viewer_inspection = viewer
        .update(cx, |_, window, cx| {
            let inspection = Inspection::enable(window, cx);
            window.draw(cx).clear();
            inspection
        })
        .unwrap();
    let rendered_rows = viewer_inspection.read_with(cx, |inspector, _| {
        inspector
            .element_tree()
            .iter()
            .filter(|node| {
                node.id
                    .path
                    .global_id
                    .to_string()
                    .contains("inspector-tree-row")
            })
            .count()
    });
    assert!(
        rendered_rows > 0 && rendered_rows < 200,
        "rendered rows: {rendered_rows}"
    );
    let last = engine.read_with(cx, |inspector, _| {
        inspector.element_tree().last().unwrap().id.clone()
    });
    cx.update(|cx| InspectorController::select_element(last.clone(), engine.entity_id(), cx));
    draw(target, cx);
    viewer
        .update(cx, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear();
        })
        .unwrap();
    let offset = cx.read(|cx| {
        InspectorController::tree_scroll(engine.entity_id(), cx)
            .handle()
            .offset()
    });
    assert!(offset.y < px(0.));
    engine.read_with(cx, |inspector, _| {
        assert_eq!(inspector.active_element_id(), Some(&last))
    });
    viewer
        .update(cx, |_, window, _| {
            Inspection::disable(window);
            window.remove_window();
        })
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn disabled_inspector_does_not_collect_element_sources(cx: &mut TestAppContext) {
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let target = cx.add_window(|_, _| ProbeTarget(calls.clone()));
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(target.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear();
        })
        .unwrap();
    };
    draw(cx);
    assert_eq!(calls.get(), 0);
    cx.update_window(target.into(), |_, window, cx| {
        Inspection::enable(window, cx)
    })
    .unwrap();
    draw(cx);
    assert!(calls.get() > 0);
    cx.update_window(target.into(), |_, window, _| Inspection::disable(window))
        .unwrap();
    calls.set(0);
    draw(cx);
    assert_eq!(calls.get(), 0);
}

// DevTool tab tests

#[gpui::test]
fn devtool_initial_tab_is_elements(cx: &mut TestAppContext) {
    let target = setup(cx);
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    let inspector = inspector(target, cx);
    let active = cx.read(|cx| InspectorController::active_tab(inspector.entity_id(), cx));
    assert_eq!(active, DevToolTab::Elements);
}

#[gpui::test]
fn devtool_tab_switch_preserves_elements_state(cx: &mut TestAppContext) {
    let target = setup(cx);
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    draw(target, cx);
    let inspector = inspector(target, cx);
    // Select an element
    let element_id = inspector.read_with(cx, |inspector, _| inspector.element_tree()[0].id.clone());
    cx.update(|cx| {
        InspectorController::select_element(element_id.clone(), inspector.entity_id(), cx);
    });
    draw(target, cx);
    // Switch to Console tab
    cx.update(|cx| {
        InspectorController::set_active_tab(DevToolTab::Console, inspector.entity_id(), cx);
    });
    let active = cx.read(|cx| InspectorController::active_tab(inspector.entity_id(), cx));
    assert_eq!(active, DevToolTab::Console);
    // Switch back to Elements
    cx.update(|cx| {
        InspectorController::set_active_tab(DevToolTab::Elements, inspector.entity_id(), cx);
    });
    draw(target, cx);
    // Element selection should be preserved
    inspector.read_with(cx, |inspector, _| {
        assert_eq!(inspector.active_element_id(), Some(&element_id));
    });
}

#[gpui::test]
fn devtool_state_tab_renders_snapshot_values(cx: &mut TestAppContext) {
    let target = setup(cx);
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    draw(target, cx);
    let inspector = inspector(target, cx);

    cx.update(|cx| {
        let mut snapshot = super::super::state::snapshot::DesktopStateSnapshot::default();
        snapshot
            .nodes
            .push(super::super::state::snapshot::StateNode {
                name: "Shell".into(),
                entries: vec![super::super::state::snapshot::StateEntry {
                    key: "focused_panel".into(),
                    value: "main".into(),
                    source: super::super::state::snapshot::StateSource::Desktop,
                }],
                children: vec![super::super::state::snapshot::StateNode::leaf(
                    "Tabs",
                    vec![super::super::state::snapshot::StateEntry {
                        key: "dirty".into(),
                        value: "true".into(),
                        source: super::super::state::snapshot::StateSource::Desktop,
                    }],
                )],
            });
        super::super::state::store::store(cx).set_snapshot(snapshot);
        InspectorController::set_active_tab(DevToolTab::State, inspector.entity_id(), cx);
    });
    draw(target, cx);
}

#[gpui::test]
fn devtool_keeps_target_sessions_independent_across_tabs(cx: &mut TestAppContext) {
    let first = setup(cx);
    let second = cx.add_window(|_, _| Target {
        width: px(300.),
        child: true,
    });
    let a_viewer = first
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    let b_viewer = second
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    assert_ne!(a_viewer.window_id(), b_viewer.window_id());
    draw(first, cx);
    draw(second, cx);
    let a = inspector(first, cx);
    let b = inspector(second, cx);
    // Switch A to Console
    cx.update(|cx| {
        InspectorController::set_active_tab(DevToolTab::Console, a.entity_id(), cx);
    });
    // B should still be on Elements
    assert_eq!(
        cx.read(|cx| InspectorController::active_tab(b.entity_id(), cx)),
        DevToolTab::Elements
    );
    // Select element in B
    let id = b.read_with(cx, |inspector, _| inspector.element_tree()[0].id.clone());
    cx.update(|cx| {
        InspectorController::select_element(id.clone(), b.entity_id(), cx);
    });
    draw(second, cx);
    // A should have no selection
    a.read_with(cx, |inspector, _| {
        assert!(inspector.active_element_id().is_none());
    });
    // B should have selection
    b.read_with(cx, |inspector, _| {
        assert_eq!(inspector.active_element_id(), Some(&id));
    });
}

#[gpui::test]
fn devtool_open_same_target_reuses_window(cx: &mut TestAppContext) {
    let target = setup(cx);
    let viewer1 = target
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    let viewer2 = target
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    assert_eq!(viewer1.window_id(), viewer2.window_id());
}
