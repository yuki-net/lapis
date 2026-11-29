use super::{
    elements::inspection::Inspection, inspector_controller::InspectorController, tool::DevToolTab,
};
use gpui::{
    Context, DivInspectorState, Entity, Inspector, IntoElement, Modifiers, Pixels, Render,
    ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, Window,
    WindowHandle, div, point, prelude::*, px, rgb,
};

struct Target {
    width: Pixels,
    child: bool,
}
impl Render for Target {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id("fixture-root").size_full().child(
            div()
                .id("fixture-parent")
                .w(self.width)
                .h(px(150.))
                .p_4()
                .border_2()
                .when(self.child, |el| {
                    el.child(
                        div()
                            .id("fixture-child")
                            .w(px(60.))
                            .h(px(40.))
                            .bg(rgb(0xff0000)),
                    )
                }),
        )
    }
}

fn setup(cx: &mut TestAppContext) -> WindowHandle<Target> {
    cx.update(|cx| {
        ui_kit::theme::init(&extension_ui_contract::ThemeId::new("lapis.dark"), None, cx)
    });
    cx.update(super::init);
    cx.add_window(|_, _| Target {
        width: px(200.),
        child: true,
    })
}

fn draw<V: 'static>(target: WindowHandle<V>, cx: &mut TestAppContext) {
    cx.update_window(target.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear();
    })
    .unwrap();
    cx.run_until_parked();
}

#[derive(Clone)]
struct DragToken;
struct DragGhost;
impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(0.))
    }
}
struct DropFixture(std::rc::Rc<std::cell::Cell<usize>>);
impl Render for DropFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drops = self.0.clone();
        div()
            .size_full()
            .flex()
            .child(
                div()
                    .id("drag-source")
                    .size(px(100.))
                    .on_drag(DragToken, |_, _, _, cx| cx.new(|_| DragGhost)),
            )
            .child(
                div()
                    .id("drop-target")
                    .size(px(100.))
                    .on_drop(move |_: &DragToken, _, _| drops.set(drops.get() + 1)),
            )
    }
}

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

fn inspector(target: WindowHandle<Target>, cx: &mut TestAppContext) -> Entity<Inspector> {
    let viewer = cx.read(|cx| {
        cx.global::<InspectorController>()
            .inspector_handle(target.window_id())
    });
    viewer
        .unwrap()
        .downcast::<Inspector>()
        .unwrap()
        .root(cx)
        .unwrap()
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

struct CachedTarget(Entity<Target>);
impl Render for CachedTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            gpui::AnyView::from(self.0.clone()).cached(gpui::StyleRefinement {
                size: gpui::SizeRefinement {
                    width: Some(px(200.).into()),
                    height: Some(px(150.).into()),
                },
                ..Default::default()
            }),
        )
    }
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

struct SourceProbe {
    div: gpui::Div,
    calls: std::rc::Rc<std::cell::Cell<usize>>,
}

struct LargeTarget;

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
            let gap = ui_kit::tokens::spacing::GAP;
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

impl Render for LargeTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().children(
            (0..3000usize).map(|index| div().id(("large-child", index)).w_full().h(px(1.))),
        )
    }
}

#[gpui::test]
fn large_tree_renders_only_viewport_rows_and_reveals_selection(cx: &mut TestAppContext) {
    cx.update(|cx| {
        ui_kit::theme::init(&extension_ui_contract::ThemeId::new("lapis.dark"), None, cx)
    });
    cx.update(super::init);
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
impl gpui::Element for SourceProbe {
    type RequestLayoutState = <gpui::Div as gpui::Element>::RequestLayoutState;
    type PrepaintState = <gpui::Div as gpui::Element>::PrepaintState;
    fn id(&self) -> Option<gpui::ElementId> {
        gpui::Element::id(&self.div)
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.calls.set(self.calls.get() + 1);
        Some(std::panic::Location::caller())
    }
    fn request_layout(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        self.div.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Self::PrepaintState {
        self.div.prepaint(id, inspector, bounds, state, window, cx)
    }
    fn paint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.div
            .paint(id, inspector, bounds, state, prepaint, window, cx);
    }
}
impl IntoElement for SourceProbe {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}
struct ProbeTarget(std::rc::Rc<std::cell::Cell<usize>>);
impl Render for ProbeTarget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        SourceProbe {
            div: div().size_full(),
            calls: self.0.clone(),
        }
    }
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
        let mut snapshot = super::state::snapshot::DesktopStateSnapshot::default();
        snapshot.nodes.push(super::state::snapshot::StateNode {
            name: "Shell".into(),
            entries: vec![super::state::snapshot::StateEntry {
                key: "focused_panel".into(),
                value: "main".into(),
                source: super::state::snapshot::StateSource::Desktop,
            }],
            children: vec![super::state::snapshot::StateNode::leaf(
                "Tabs",
                vec![super::state::snapshot::StateEntry {
                    key: "dirty".into(),
                    value: "true".into(),
                    source: super::state::snapshot::StateSource::Desktop,
                }],
            )],
        });
        super::state::store::store(cx).set_snapshot(snapshot);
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
