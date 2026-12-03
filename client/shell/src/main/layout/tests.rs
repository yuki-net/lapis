use super::*;

struct Empty;
impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
struct Fixture {
    shell: gpui::Entity<Shell>,
    size: (f32, f32),
}
impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(self.size.0))
            .h(px(self.size.1))
            .flex()
            .child(self.shell.update(cx, |shell, cx| {
                {
                    let geometry = crate::dock_geometry::DockGeometry::single_zone(
                        &shell.shell.layout,
                        ZonePosition::Left,
                        self.size,
                    );
                    shell.render_zone(
                        ZonePosition::Left,
                        &geometry,
                        client_ui_kit::time::Instant::now(),
                        cx,
                    )
                }
                .flex_1()
            }))
    }
}

#[gpui::test]
fn gpui_panels_fit_after_window_shrink_and_restore(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        let shell = cx.new(|cx| {
            Shell::new(
                document.into(),
                HashMap::new(),
                crate::test_support::registry(),
                cx,
            )
        });
        shell.update(cx, |shell, _| {
            let a = PanelTab::tool("a");
            let b = PanelTab::tool("b");
            let c = PanelTab::tool("c");
            let first = shell.shell.layout.open_tab(ZonePosition::Left, a).unwrap();
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Left, b.clone())
                .unwrap();
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Left, c.clone())
                .unwrap();
            let second = shell
                .shell
                .layout
                .drop_tab(
                    &first,
                    &b,
                    &PanelDrop::Edge {
                        panel: first.clone(),
                        edge: PanelEdge::Right,
                    },
                    (1000.0, 700.0),
                    client_ui_kit::time::Instant::now(),
                )
                .unwrap();
            shell
                .shell
                .layout
                .drop_tab(
                    &first,
                    &c,
                    &PanelDrop::Edge {
                        panel: second,
                        edge: PanelEdge::Right,
                    },
                    (1000.0, 700.0),
                    client_ui_kit::time::Instant::now(),
                )
                .unwrap();
        });
        Fixture {
            shell,
            size: (1000.0, 700.0),
        }
    });
    let shell = window
        .update(cx, |fixture, _, _| fixture.shell.clone())
        .unwrap();
    let before = shell.read_with(cx, |shell, _| shell.shell.layout.capture());
    let mut original = None;
    for size in [(1000.0, 700.0), (240.0, 180.0), (4.0, 4.0), (1000.0, 700.0)] {
        window
            .update(cx, |fixture, window, cx| {
                fixture.size = size;
                fixture
                    .shell
                    .update(cx, |shell, _| shell.panel_bounds.borrow_mut().clear());
                window.refresh();
            })
            .unwrap();
        cx.update_window(window.into(), |_, window, cx| {
            window.draw(cx).clear();
        })
        .unwrap();
        let bounds = shell.read_with(cx, |shell, _| {
            assert_eq!(shell.shell.layout.capture(), before);
            shell.panel_bounds.borrow().clone()
        });
        assert_eq!(bounds.len(), 3);
        if size == (1000.0, 700.0) {
            assert!(
                bounds
                    .values()
                    .all(|bounds| bounds.size.width > px(32.0) && bounds.size.height > px(32.0))
            );
        }
        for bounds in bounds.values() {
            assert!(f32::from(bounds.origin.x) >= -0.1 && f32::from(bounds.origin.y) >= -0.1);
            assert!(
                f32::from(bounds.origin.x + bounds.size.width) <= size.0 + 0.1,
                "{bounds:?} in {size:?}"
            );
            assert!(
                f32::from(bounds.origin.y + bounds.size.height) <= size.1 + 0.1,
                "{bounds:?} in {size:?}"
            );
        }
        if size == (1000.0, 700.0) {
            if let Some(original) = &original {
                assert_eq!(&bounds, original);
            } else {
                original = Some(bounds);
            }
        }
    }
}

#[gpui::test]
fn panel_frame_applies_shared_content_padding_to_every_view(cx: &mut gpui::TestAppContext) {
    use gpui::{IntoElement, div, prelude::*};

    struct Probe;
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("panel-content-probe")
                .debug_selector(|| "panel-content-probe".into())
                .w_full()
                .h(px(10.0))
        }
    }

    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let (shell, visual) = cx.add_window_view(|_, cx| {
        let document = cx.new(|_| Empty);
        let probe = cx.new(|_| Probe);
        let views = HashMap::from([(crate::ids::VIEW_FILES.into(), probe.into())]);
        let mut shell = Shell::new(document.into(), views, crate::test_support::registry(), cx);
        shell.open_view_in_zone(ZonePosition::Main, crate::ids::VIEW_FILES.into(), cx);
        shell
    });
    visual.simulate_resize(gpui::size(px(900.), px(600.)));
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    let panel = shell.read_with(visual, |shell, _| {
        let panel_id = shell
            .shell
            .layout
            .first_panel_in_zone(ZonePosition::Main)
            .unwrap();
        shell.panel_bounds.borrow()[&panel_id]
    });
    let probe = visual.debug_bounds("panel-content-probe").unwrap();
    let padding = f32::from(tokens::spacing::PANEL_CONTENT_X);
    assert_eq!(
        f32::from(probe.origin.x),
        f32::from(panel.origin.x) + padding,
        "panel={panel:?} probe={probe:?}"
    );
    assert_eq!(
        f32::from(probe.right()),
        f32::from(panel.right()) - padding,
        "panel={panel:?} probe={probe:?}"
    );
}

#[gpui::test]
fn panel_content_keeps_horizontal_padding_and_keeps_wide_content_scrollable(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::{IntoElement, div, prelude::*};

    struct Content {
        state: client_ui_kit::components::ScrollState,
    }
    impl Render for Content {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let wide = div()
                .id("panel-content-probe")
                .debug_selector(|| "panel-content-probe".into())
                .w(px(2000.0))
                .h(px(10.0));
            client_ui_kit::components::panel_content(client_ui_kit::components::scroll_viewport(
                "panel-content-scroll",
                client_ui_kit::components::ScrollAxis::Both,
                &self.state,
                wide,
                cx,
            ))
            .w(px(320.0))
            .h(px(100.0))
        }
    }

    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let (view, visual) = cx.add_window_view(|_, _| Content {
        state: client_ui_kit::components::ScrollState::new(),
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    let padding = tokens::spacing::PANEL_CONTENT_X;
    let probe = visual.debug_bounds("panel-content-probe").unwrap();
    assert_eq!(probe.origin.x, padding, "probe={probe:?}");
    view.read_with(visual, |view, _| {
        let max = client_ui_kit::gpui_compat::max_offset(&view.state.handle());
        // 左右の余白を差し引いた表示幅を内容幅から引いた値が最大スクロール量になる。
        // 左余白だけでは右余白の有無を区別できないため、両方をこの値で検証する。
        let expected = px(2000.0) - (px(320.0) - padding * 2.0);
        assert_eq!(max.width, expected, "max={max:?}");
        assert!(
            max.width > px(0.0),
            "wide content must stay horizontally scrollable: {max:?}"
        );
    });
}

#[gpui::test]
fn preview_rectangle_matches_the_committed_gpui_panel(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        let shell = cx.new(|cx| {
            Shell::new(
                document.into(),
                HashMap::new(),
                crate::test_support::registry(),
                cx,
            )
        });
        shell.update(cx, |shell, _| {
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Left, PanelTab::tool("a"))
                .unwrap();
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Left, PanelTab::tool("b"))
                .unwrap();
        });
        Fixture {
            shell,
            size: (900.0, 600.0),
        }
    });
    let shell = window
        .update(cx, |fixture, _, _| fixture.shell.clone())
        .unwrap();
    let (target, expected) = shell.update(cx, |shell, _| {
        let tab = PanelTab::tool("b");
        let source = shell.shell.layout.find_tab(&tab).unwrap();
        let drop = PanelDrop::Edge {
            panel: source.clone(),
            edge: PanelEdge::Right,
        };
        let now = client_ui_kit::time::Instant::now();
        let (preview, id) = shell
            .shell
            .layout
            .preview_drop(&source, &tab, &drop, (900.0, 600.0), now)
            .unwrap();
        let geometry = crate::dock_geometry::DockGeometry::single_zone(
            &preview,
            ZonePosition::Left,
            (900.0, 600.0),
        );
        let rect = geometry.panels[&id];
        let rect = (rect.x, rect.y, rect.width, rect.height);
        assert_eq!(
            shell
                .shell
                .layout
                .drop_tab(&source, &tab, &drop, (900.0, 600.0), now),
            Ok(id.clone())
        );
        (id, rect)
    });
    window.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear();
    })
    .unwrap();
    let actual = shell.read_with(cx, |shell, _| shell.panel_bounds.borrow()[&target]);
    assert!(
        (f32::from(actual.origin.x) - expected.0).abs() < 1.0,
        "actual={actual:?} expected={expected:?}"
    );
    assert!((f32::from(actual.origin.y) - expected.1).abs() < 1.0);
    assert!((f32::from(actual.size.width) - expected.2).abs() < 1.0);
    assert!((f32::from(actual.size.height) - expected.3).abs() < 1.0);
}
