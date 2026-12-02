use super::*;

pub(super) async fn verify_panel_layout_resize(
    root: &WeakEntity<DesktopRoot>,
    handle: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    let (original, document, saved, size) = handle
        .update(cx, |_, window, cx| {
            let (shell, document) = root
                .update(cx, |root, cx| {
                    (root.shell.clone(), root.editor.read(cx).document_id())
                })
                .unwrap();
            let original = shell.update(cx, |shell, _| {
                let original = shell.shell.layout.clone();
                let left = shell
                    .shell
                    .layout
                    .first_panel_in_zone(ZonePosition::Left)
                    .unwrap();
                let first = crate::shell::PanelTab::tool(crate::features::id::VIEW_PREVIEW);
                let second = crate::shell::PanelTab::tool(crate::features::id::VIEW_SEARCH);
                let source = shell
                    .shell
                    .layout
                    .open_tab(ZonePosition::Left, first.clone())
                    .unwrap();
                let extra = shell
                    .shell
                    .layout
                    .drop_tab(
                        &source,
                        &first,
                        &crate::shell::PanelDrop::Edge {
                            panel: left,
                            edge: crate::shell::PanelEdge::Right,
                        },
                        (800.0, 600.0),
                        crate::time::Instant::now(),
                    )
                    .unwrap();
                let source = shell
                    .shell
                    .layout
                    .open_tab(ZonePosition::Left, second.clone())
                    .unwrap();
                shell
                    .shell
                    .layout
                    .drop_tab(
                        &source,
                        &second,
                        &crate::shell::PanelDrop::Edge {
                            panel: extra,
                            edge: crate::shell::PanelEdge::Right,
                        },
                        (800.0, 600.0),
                        crate::time::Instant::now(),
                    )
                    .unwrap();
                original
            });
            let saved = shell.read(cx).shell.layout.capture();
            (original, document, saved, window.viewport_size())
        })
        .unwrap();
    for requested in [gpui::size(gpui::px(480.0), gpui::px(320.0)), size] {
        handle
            .update(cx, |_, window, _| window.resize(requested))
            .unwrap();
        crate::timer::Timer::after(std::time::Duration::from_millis(150)).await;
        handle
            .update(cx, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear();
                root.update(cx, |root, cx| {
                    assert_eq!(root.editor.read(cx).document_id(), document);
                    let shell = root.shell.read(cx);
                    assert_eq!(shell.shell.layout.capture(), saved);
                    let viewport = window.viewport_size();
                    for bounds in shell.panel_bounds.borrow().values() {
                        assert!(
                            bounds.origin.x >= gpui::px(0.0) && bounds.origin.y >= gpui::px(0.0)
                        );
                        assert!(
                            bounds.origin.x + bounds.size.width <= viewport.width + gpui::px(1.0)
                        );
                        assert!(
                            bounds.origin.y + bounds.size.height <= viewport.height + gpui::px(1.0)
                        );
                    }
                })
                .unwrap();
            })
            .unwrap();
    }
    root.update(cx, |root, cx| {
        root.shell.update(cx, |shell, cx| {
            shell.shell.layout = original;
            cx.notify();
        });
    })
    .unwrap();
    eprintln!("SMOKE Panel layout resize preserves layout and document OK");
}
