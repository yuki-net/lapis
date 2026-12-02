use super::*;

#[gpui::test]
fn gpui_drop_waits_for_the_drag_start_button(cx: &mut TestAppContext) {
    let drops = std::rc::Rc::new(std::cell::Cell::new(0));
    let target = cx.add_window(|_, _| DropFixture(drops.clone()));
    draw(target, cx);
    let mut visual = VisualTestContext::from_window(target.into(), cx);
    visual.simulate_mouse_down(
        point(px(10.), px(10.)),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    visual.simulate_mouse_move(
        point(px(30.), px(10.)),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    assert!(visual.read(|cx| cx.has_active_drag()));
    draw(target, cx);
    visual.simulate_mouse_move(
        point(px(130.), px(10.)),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    draw(target, cx);
    visual.simulate_mouse_up(
        point(px(130.), px(10.)),
        gpui::MouseButton::Right,
        Modifiers::none(),
    );
    assert_eq!(drops.get(), 0);
    assert!(visual.read(|cx| cx.has_active_drag()));
    visual.simulate_mouse_up(
        point(px(130.), px(10.)),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    assert_eq!(drops.get(), 1);
    assert!(!visual.read(|cx| cx.has_active_drag()));
}

#[gpui::test]
fn external_tree_selection_hover_details_and_refresh(cx: &mut TestAppContext) {
    let target = setup(cx);
    let before = target
        .update(cx, |_, window, _| window.viewport_size())
        .unwrap();
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    draw(target, cx);
    let inspector = inspector(target, cx);
    let (parent, child) = inspector.read_with(cx, |inspector, _| {
        let nodes = inspector.element_tree();
        let parent = nodes
            .iter()
            .find(|node| {
                node.id
                    .path
                    .global_id
                    .to_string()
                    .ends_with("fixture-parent")
            })
            .unwrap();
        let child = nodes
            .iter()
            .find(|node| {
                node.id
                    .path
                    .global_id
                    .to_string()
                    .ends_with("fixture-child")
            })
            .unwrap();
        assert_eq!(child.parent.as_ref(), Some(&parent.id));
        assert_eq!(parent.bounds.size.width, px(200.));
        (parent.id.clone(), child.id.clone())
    });
    target
        .update(cx, |_, window, cx| {
            assert_eq!(window.viewport_size(), before);
            assert!(window.select_inspector_element(child.clone(), cx));
            assert!(window.preview_inspector_element(Some(parent.clone()), cx));
        })
        .unwrap();
    draw(target, cx);
    inspector.read_with(cx, |inspector, _| {
        assert_eq!(inspector.active_element_id(), Some(&child));
        assert_eq!(inspector.hovered_element_id(), Some(&parent));
        let details = inspector
            .active_element_state::<DivInspectorState>()
            .unwrap();
        assert_eq!(details.bounds.size.width, px(60.));
        assert_eq!(
            details.base_style.background.as_ref(),
            Some(&rgb(0xff0000).into())
        );
        assert_eq!(
            inspector
                .hovered_element_state::<DivInspectorState>()
                .unwrap()
                .bounds
                .size
                .width,
            px(200.)
        );
    });
    target
        .update(cx, |target, _, _| {
            target.width = px(250.);
            target.child = false;
        })
        .unwrap();
    draw(target, cx);
    inspector.read_with(cx, |inspector, _| {
        assert!(inspector.active_element_id().is_none());
        assert_eq!(
            inspector
                .hovered_element_state::<DivInspectorState>()
                .unwrap()
                .bounds
                .size
                .width,
            px(250.)
        );
    });
    target
        .update(cx, |_, window, cx| {
            assert!(!window.select_inspector_element(child, cx));
            assert!(window.select_inspector_element(parent, cx));
            Inspection::refresh(&inspector, window, cx);
        })
        .unwrap();
    draw(target, cx);
    inspector.read_with(cx, |inspector, _| assert!(!inspector.is_picking()));
}

#[gpui::test]
fn close_reopen_target_release_and_delayed_viewer_update(cx: &mut TestAppContext) {
    let target = setup(cx);
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    draw(target, cx);
    let old = inspector(target, cx);
    let weak = old.downgrade();
    cx.update(|cx| {
        // 通知のdeferが残った状態でviewerを閉じても、Targetは生き続ける。
        old.update(cx, |_, cx| cx.emit(gpui::InspectorUpdated));
        let viewer = cx
            .global::<InspectorController>()
            .inspector_handle(target.window_id())
            .unwrap();
        viewer
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    });
    cx.run_until_parked();
    assert!(
        target
            .update(cx, |_, window, cx| !window.is_inspector_picking(cx))
            .unwrap()
    );
    drop(old);
    cx.run_until_parked();
    assert!(weak.upgrade().is_none());
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    draw(target, cx);
    let viewer = cx.read(|cx| {
        cx.global::<InspectorController>()
            .inspector_handle(target.window_id())
            .unwrap()
    });
    target
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(viewer.update(cx, |_, _, _| ()).is_err());
}
