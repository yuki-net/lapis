use super::*;

#[gpui::test]
fn pick_and_wheel_use_target_hit_testing(cx: &mut TestAppContext) {
    let target = setup(cx);
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    let inspector = inspector(target, cx);
    inspector.update(cx, |inspector, _| inspector.start_picking());
    draw(target, cx);
    let mut visual = VisualTestContext::from_window(target.into(), cx);
    visual.simulate_mouse_move(point(px(25.), px(25.)), None, Modifiers::none());
    draw(target, cx);
    let first = inspector.read_with(cx, |inspector, _| {
        inspector.active_element_id().cloned().unwrap()
    });
    visual.simulate_event(ScrollWheelEvent {
        position: point(px(25.), px(25.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(36.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
    });
    draw(target, cx);
    let second = inspector.read_with(cx, |inspector, _| {
        inspector.active_element_id().cloned().unwrap()
    });
    assert_ne!(first, second);
    visual.simulate_click(point(px(25.), px(25.)), Modifiers::none());
    draw(target, cx);
    inspector.read_with(cx, |inspector, _| {
        assert!(!inspector.is_picking());
        assert!(
            inspector
                .active_element_state::<DivInspectorState>()
                .is_some()
        );
    });
}

#[gpui::test]
fn idle_inspector_keeps_cached_descendants(cx: &mut TestAppContext) {
    let child = cx.new(|_| Target {
        width: px(200.),
        child: false,
    });
    let target = cx.add_window(|_, _| CachedTarget(child));
    let inspector = cx
        .update_window(target.into(), |_, window, cx| {
            Inspection::enable(window, cx)
        })
        .unwrap();
    // add_windowの初回描画に存在しなかったcached viewを、Inspector表示後に追加する。
    let fresh = cx.new(|_| Target {
        width: px(200.),
        child: true,
    });
    target.update(cx, |target, _, _| target.0 = fresh).unwrap();
    cx.update_window(target.into(), |_, window, cx| {
        window.draw(cx).clear();
    })
    .unwrap();
    let revision = inspector.read_with(cx, |inspector, _| {
        assert!(inspector.element_tree().iter().any(|node| {
            node.id
                .path
                .global_id
                .to_string()
                .ends_with("fixture-child")
        }));
        inspector.tree_revision()
    });
    // refreshせずに再描画してもcached subtreeをTreeから落とさない。
    cx.update_window(target.into(), |_, window, cx| {
        window.draw(cx).clear();
    })
    .unwrap();
    inspector.read_with(cx, |inspector, _| {
        assert_eq!(inspector.tree_revision(), revision)
    });
    cx.update_window(target.into(), |_, window, _| Inspection::disable(window))
        .unwrap();
    drop(inspector);
    cx.run_until_parked();
}

#[gpui::test]
fn deferred_old_ui_action_is_rejected_after_reopen(cx: &mut TestAppContext) {
    let target = setup(cx);
    target
        .update(cx, |_, window, cx| {
            InspectorController::toggle(window, cx).unwrap()
        })
        .unwrap();
    let old = inspector(target, cx);
    let called = std::rc::Rc::new(std::cell::Cell::new(false));
    let captured = called.clone();
    cx.update(|cx| {
        old.update(cx, |_, cx| {
            InspectorController::defer(cx, move |_, _| captured.set(true))
        });
        cx.update_window(target.into(), |_, window, cx| {
            assert!(!InspectorController::toggle(window, cx).unwrap());
            assert!(InspectorController::toggle(window, cx).unwrap());
        })
        .unwrap();
    });
    cx.run_until_parked();
    assert!(!called.get());
    assert_ne!(old.entity_id(), inspector(target, cx).entity_id());
}

#[gpui::test]
fn controller_keeps_target_sessions_and_ui_state_independent(cx: &mut TestAppContext) {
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
    let same = first
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    assert_eq!(a_viewer.window_id(), same.window_id());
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
    assert_ne!(a.entity_id(), b.entity_id());
    let parent = a.read_with(cx, |inspector, _| {
        inspector
            .element_tree()
            .iter()
            .find(|node| {
                node.id
                    .path
                    .global_id
                    .to_string()
                    .ends_with("fixture-parent")
            })
            .unwrap()
            .id
            .clone()
    });
    cx.update(|cx| {
        InspectorController::select_element(parent.clone(), a.entity_id(), cx);
        InspectorController::hover_element(Some(parent.clone()), a.entity_id(), cx);
        InspectorController::toggle_tree_node(parent.clone(), a.entity_id(), cx);
    });
    draw(first, cx);
    draw(second, cx);
    b.read_with(cx, |inspector, _| {
        assert!(inspector.active_element_id().is_none());
        assert!(inspector.hovered_element_id().is_none());
    });
    let a_rows = a.update(cx, |inspector, cx| {
        InspectorController::tree_rows(inspector, cx.entity_id(), cx)
    });
    let b_rows = b.update(cx, |inspector, cx| {
        InspectorController::tree_rows(inspector, cx.entity_id(), cx)
    });
    assert!(a_rows.len() < b_rows.len());
    // 共通ScrollStateのhandleを別sessionへ渡していないことを確認する。
    let (a_scroll, b_scroll) = cx.read(|cx| {
        (
            InspectorController::tree_scroll(a.entity_id(), cx),
            InspectorController::tree_scroll(b.entity_id(), cx),
        )
    });
    assert!(!a_scroll.shares_state_with(&b_scroll));
    a_viewer
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(
        first
            .update(cx, |target, _, _| target.width = px(220.))
            .is_ok()
    );
    assert!(b_viewer.update(cx, |_, _, _| ()).is_ok());
    let reopened = first
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    assert_ne!(reopened.window_id(), a_viewer.window_id());
    assert_ne!(a.entity_id(), inspector(first, cx).entity_id());
    second
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(b_viewer.update(cx, |_, _, _| ()).is_err());
    assert!(reopened.update(cx, |_, _, _| ()).is_ok());
    first
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(reopened.update(cx, |_, _, _| ()).is_err());
}

#[gpui::test]
fn old_target_handle_and_delayed_ui_cannot_attach_to_a_new_window(cx: &mut TestAppContext) {
    let old_target = setup(cx);
    old_target
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    let old = inspector(old_target, cx);
    let called = std::rc::Rc::new(std::cell::Cell::new(false));
    let captured = called.clone();
    cx.update(|cx| {
        old.update(cx, |_, cx| {
            InspectorController::defer(cx, move |_, _| captured.set(true))
        });
        cx.update_window(old_target.into(), |_, window, _| window.remove_window())
            .unwrap();
    });
    cx.run_until_parked();
    let replacement = cx.add_window(|_, _| Target {
        width: px(150.),
        child: true,
    });
    replacement
        .update(cx, |_, window, cx| {
            InspectorController::open(window, cx).unwrap()
        })
        .unwrap();
    assert_ne!(replacement.window_id(), old_target.window_id());
    assert!(old_target.update(cx, |_, _, _| ()).is_err());
    assert!(!called.get());
    assert_ne!(old.entity_id(), inspector(replacement, cx).entity_id());
    old.update(cx, |_, cx| cx.emit(gpui::InspectorUpdated));
    cx.run_until_parked();
    assert!(replacement.update(cx, |_, _, _| ()).is_ok());
}

#[gpui::test]
fn gpui_inspection_state_is_owned_by_each_target(cx: &mut TestAppContext) {
    let first = cx.add_window(|_, _| Target {
        width: px(200.),
        child: true,
    });
    let second = cx.add_window(|_, _| Target {
        width: px(300.),
        child: true,
    });
    let a = cx
        .update_window(first.into(), |_, window, cx| Inspection::enable(window, cx))
        .unwrap();
    let b = cx
        .update_window(second.into(), |_, window, cx| {
            Inspection::enable(window, cx)
        })
        .unwrap();
    draw(first, cx);
    draw(second, cx);
    let id = a.read_with(cx, |inspector, _| inspector.element_tree()[0].id.clone());
    cx.update_window(first.into(), |_, window, cx| {
        assert!(window.select_inspector_element(id.clone(), cx))
    })
    .unwrap();
    cx.update_window(second.into(), |_, window, cx| {
        assert!(!window.select_inspector_element(id, cx))
    })
    .unwrap();
    b.read_with(cx, |inspector, _| {
        assert!(inspector.active_element_id().is_none())
    });
    cx.update_window(first.into(), |_, window, _| Inspection::disable(window))
        .unwrap();
    b.update(cx, |inspector, _| inspector.start_picking());
    assert!(
        second
            .update(cx, |_, window, cx| window.is_inspector_picking(cx))
            .unwrap()
    );
    assert!(
        !first
            .update(cx, |_, window, cx| window.is_inspector_picking(cx))
            .unwrap()
    );
}
