use super::*;
use gpui::ScrollHandle;
use protocol_types::terminal::{TerminalCursor, TerminalId};

#[test]
fn visible_row_range_clamps_old_offsets_and_keeps_overscan() {
    for (total, visible, first, expected) in [
        (100, 20, 10, 10..32),
        (20, 10, 1_000, 10..20),
        (5, 20, 1_000, 0..5),
        (0, 20, 1_000, 0..0),
    ] {
        assert_eq!(visible_row_range(total, visible, first), expected);
    }
}

#[test]
fn caret_shape_changes_only_the_painted_rectangle() {
    let cursor = TerminalCursor {
        row: 2,
        column: 3,
        visible: true,
    };
    let origin = gpui::point(px(10.0), px(20.0));
    let cell_width = px(8.0);
    let row_height = px(20.0);

    let block = caret_bounds(
        origin,
        cursor,
        cell_width,
        row_height,
        protocol_types::settings::TerminalCaretShape::Block,
    );
    let bar = caret_bounds(
        origin,
        cursor,
        cell_width,
        row_height,
        protocol_types::settings::TerminalCaretShape::Bar,
    );
    let underline = caret_bounds(
        origin,
        cursor,
        cell_width,
        row_height,
        protocol_types::settings::TerminalCaretShape::Underline,
    );

    assert_eq!(block.origin, gpui::point(px(34.0), px(60.0)));
    assert_eq!(block.size, gpui::size(cell_width, row_height));
    assert!(bar.size.width < cell_width);
    assert_eq!(bar.size.height, row_height);
    assert_eq!(underline.size.width, cell_width);
    assert!(underline.size.height < row_height);
    assert_eq!(
        underline.origin.y + underline.size.height,
        block.origin.y + row_height
    );
}

fn output(id: &str, revision: u64) -> Option<(TerminalId, u64)> {
    Some((TerminalId::new(id), revision))
}

#[test]
fn scroll_follow_reserves_retry_then_finishes_with_unchanged_output() {
    let mut state = None;
    let handle = ScrollHandle::new();
    let row_height = px(16.0);
    assert!(follow_output(
        &mut state,
        output("first", 1),
        true,
        Some(120),
        &handle,
        px(0.0),
        row_height
    ));
    assert_eq!(state, Some(None));
    assert!(!retry_after_layout(&state, px(0.0)));
    assert!(retry_after_layout(&state, px(320.0)));
    assert!(!follow_output(
        &mut state,
        output("first", 1),
        true,
        Some(120),
        &handle,
        px(320.0),
        row_height
    ));
    assert_eq!(handle.offset().y, px(320.0 - 121.0 * 16.0));
    assert_eq!(state, Some(output("first", 1)));
    assert!(!retry_after_layout(&state, px(320.0)));
}

#[test]
fn scroll_follow_with_layout_scrolls_immediately_and_only_once() {
    let mut state = None;
    let handle = ScrollHandle::new();
    let row_height = px(16.0);
    assert!(!follow_output(
        &mut state,
        output("first", 1),
        true,
        Some(120),
        &handle,
        px(320.0),
        row_height
    ));
    assert_eq!(state, Some(output("first", 1)));
    assert_eq!(handle.offset().y, px(-1616.0));
    handle.set_offset(gpui::point(px(0.0), px(0.0)));
    assert!(!follow_output(
        &mut state,
        output("first", 1),
        true,
        Some(120),
        &handle,
        px(320.0),
        row_height
    ));
    assert_eq!(handle.offset().y, px(0.0));
}

#[test]
fn scroll_follow_completes_pending_without_cursor_or_focus() {
    for (focused, cursor) in [(true, None), (false, Some(120))] {
        let mut state = Some(None);
        assert!(!follow_output(
            &mut state,
            output("first", 1),
            focused,
            cursor,
            &ScrollHandle::new(),
            px(0.0),
            px(16.0)
        ));
        assert_eq!(state, Some(output("first", 1)));
    }
}

#[test]
fn scroll_follow_retries_after_terminal_switch_and_new_snapshot_revision() {
    let handle = ScrollHandle::new();
    let row_height = px(16.0);
    let mut state = Some(output("first", 1));
    for next in [output("second", 1), output("first", 1), output("first", 2)] {
        assert!(follow_output(
            &mut state,
            next.clone(),
            true,
            Some(120),
            &handle,
            px(0.0),
            row_height
        ));
        assert!(retry_after_layout(&state, px(320.0)));
        assert!(!follow_output(
            &mut state,
            next.clone(),
            true,
            Some(120),
            &handle,
            px(320.0),
            row_height
        ));
        assert_eq!(state, Some(next));
    }
}

#[cfg(test)]
mod declaration_tests {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use client_terminal_state::TerminalSession;
    use gpui::{Modifiers, TestAppContext};
    use protocol_types::editor_core::ConversationId;
    use protocol_types::extension_ui::CORE_OWNER;
    use protocol_types::terminal::{
        TerminalBackend, TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalSize,
        TerminalSnapshot, TerminalStatus,
    };

    use super::*;
    use crate::TerminalFeature;
    use crate::TerminalFeatureEvent;

    #[derive(Default)]
    struct StubBackend {
        terminated: AtomicUsize,
    }

    impl TerminalBackend for StubBackend {
        fn start(&self, _: &Path, _: u16, _: u16) -> Result<TerminalId, TerminalError> {
            Ok(TerminalId::new("terminal-0"))
        }
        fn input(&self, _: &TerminalId, _: &TerminalInput) -> Result<(), TerminalError> {
            Ok(())
        }
        fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
            Ok(())
        }
        fn drain(&self, _: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
            Ok(Vec::new())
        }
        fn terminate(&self, _: &TerminalId) -> Result<(), TerminalError> {
            self.terminated.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    fn snapshot(id: &str) -> TerminalSnapshot {
        TerminalSnapshot::empty(
            TerminalId::new(id),
            "workspace".into(),
            TerminalStatus::Running,
            TerminalSize::new(80, 24),
        )
    }

    fn open_feature<'a>(
        cx: &'a mut TestAppContext,
        backend: &Arc<StubBackend>,
    ) -> (
        gpui::Entity<TerminalFeature>,
        &'a mut gpui::VisualTestContext,
    ) {
        cx.update(|cx| {
            client_ui_kit::theme::init(
                &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
                None,
                cx,
            )
        });
        cx.add_window_view(|_, cx| {
            TerminalFeature::test_new(
                TerminalSession::new(backend.clone()),
                Some("workspace".into()),
                ConversationId::new("task-a"),
                cx,
            )
        })
    }

    fn draw(visual: &mut gpui::VisualTestContext) {
        visual.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear();
        });
    }

    #[gpui::test]
    fn declared_context_menu_applies_session_conditions(cx: &mut TestAppContext) {
        let (feature, _visual) = open_feature(cx, &Arc::new(StubBackend::default()));
        let _ = _visual;
        feature.update(cx, |feature, _| {
            let menu = super::super::menu::resolved(feature);
            assert!(menu.validate(CORE_OWNER).is_ok());
            // 新しいタブ + 拡大/縮小/全体表示 + Host の端末を探す。
            assert_eq!(menu.visible_items(&feature.menu_context()).len(), 10);
            let new = menu
                .items
                .iter()
                .find(|item| item.id == "snowfairy.core.terminal.menu.new")
                .expect("new tab item must be declared");
            assert!(new.enabled.matches(&feature.menu_context()));
            feature.terminals.push(snapshot("terminal-0"));
            feature.selected = Some(TerminalId::new("terminal-0"));
            let context = feature.menu_context();
            assert!(new.enabled.matches(&context) && new.visibility.matches(&context));
        });
    }

    #[gpui::test]
    fn context_menu_command_emits_the_declared_action(cx: &mut TestAppContext) {
        let backend = Arc::new(StubBackend::default());
        let (feature, visual) = open_feature(cx, &backend);
        let requested = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = requested.clone();
        let observed = feature.clone();
        let observer = visual.update(|_, cx| {
            cx.new(|cx| {
                let subscription = cx.subscribe(&observed, move |_: &mut Observer, _, event, _| {
                    if matches!(event, TerminalFeatureEvent::NewTabRequested) {
                        counted.set(counted.get() + 1);
                    }
                });
                Observer {
                    _subscription: subscription,
                }
            })
        });
        feature.update(visual, |feature, cx| {
            feature.terminals.push(snapshot("terminal-0"));
            feature.selected = Some(TerminalId::new("terminal-0"));
            feature.context_menu = Some(());
            feature.context_anchor = Some(gpui::point(gpui::px(8.0), gpui::px(8.0)));
            cx.notify();
        });
        draw(visual);
        let item = visual
            .debug_bounds("snowfairy.core.terminal.menu.new")
            .expect("declared menu item must be drawn");
        visual.simulate_click(item.center(), Modifiers::none());
        visual.run_until_parked();
        assert_eq!(requested.get(), 1);
        feature.read_with(visual, |feature, _| assert!(feature.context_menu.is_none()));
        drop(observer);
    }

    struct Observer {
        _subscription: gpui::Subscription,
    }

    impl gpui::Render for Observer {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            div()
        }
    }

    #[gpui::test]
    fn terminate_dialog_confirms_with_enter(cx: &mut TestAppContext) {
        let backend = Arc::new(StubBackend::default());
        let (feature, visual) = open_feature(cx, &backend);
        feature.update(visual, |feature, cx| {
            feature.terminals.push(snapshot("terminal-0"));
            feature.selected = Some(TerminalId::new("terminal-0"));
            feature.confirm_terminate(cx);
            cx.notify();
        });
        draw(visual);
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert_eq!(backend.terminated.load(Ordering::Relaxed), 1);
        feature.read_with(visual, |feature, _| assert!(feature.dialog.is_none()));
    }

    #[gpui::test]
    fn terminate_dialog_cancels_with_escape(cx: &mut TestAppContext) {
        let backend = Arc::new(StubBackend::default());
        let (feature, visual) = open_feature(cx, &backend);
        feature.update(visual, |feature, cx| {
            feature.terminals.push(snapshot("terminal-0"));
            feature.selected = Some(TerminalId::new("terminal-0"));
            feature.confirm_terminate(cx);
            cx.notify();
        });
        draw(visual);
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert_eq!(backend.terminated.load(Ordering::Relaxed), 0);
        feature.read_with(visual, |feature, _| assert!(feature.dialog.is_none()));
    }
    #[gpui::test]
    fn resolved_menu_appends_profile_and_attach_items(cx: &mut TestAppContext) {
        let (feature, _) = open_feature(cx, &Arc::new(StubBackend::default()));
        feature.update(cx, |feature, _| {
            feature.profiles = protocol_types::terminal::TerminalProfiles::new(
                vec![protocol_types::terminal::TerminalProfile {
                    id: protocol_types::terminal::TerminalProfileId::new("pwsh"),
                    name: "PowerShell".into(),
                    program: "pwsh".into(),
                    args: Vec::new(),
                    env: Default::default(),
                }],
                Some(protocol_types::terminal::TerminalProfileId::new("pwsh")),
            );
            feature.default_profile =
                Some(protocol_types::terminal::TerminalProfileId::new("pwsh"));
            feature.discovered.push(snapshot("host-1"));
            feature.discovered.push(snapshot("host-2"));
            let menu = super::super::menu::resolved(feature);
            let found = menu
                .items
                .iter()
                .find(|item| item.id.contains(".profile.pwsh"))
                .unwrap();
            assert_eq!((found.indent, found.selected), (1, true));
            assert!(found.command.is_some());
            let orders = menu.items.iter().map(|item| item.order).collect::<Vec<_>>();
            let mut unique = orders.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(orders.len(), unique.len(), "menu order must be unique");
            let attach = menu
                .items
                .iter()
                .find(|item| item.id.ends_with(".attach.host-2"))
                .unwrap();
            let terminate = menu
                .items
                .iter()
                .find(|item| item.id.ends_with(".menu.terminate"))
                .unwrap();
            assert!(attach.order < terminate.order);
        });
    }
}

/// 全体フィットは画面全体が収まり、拡大すると横幅までに留まる。
#[test]
fn fit_scale_fits_the_whole_screen_and_stops_at_the_width() {
    let metrics = TerminalMetrics {
        cell_width: px(10.0),
        row_height: px(20.0),
        font_family: "Test".into(),
        font_size: px(13.0),
    };
    // 800x480 の画面を、横 800・縦 100 の表示領域で見る。
    let screen = protocol_types::terminal::TerminalScreen::empty(
        protocol_types::terminal::TerminalSize::new(80, 24),
    );
    let viewport = gpui::size(px(800.0), px(100.0));
    let fit = fit_scale(&metrics, viewport, &screen, 0);
    assert!(
        (fit - 100.0 / 480.0).abs() < 0.001,
        "全体が収まる倍率: {fit}"
    );
    // 拡大は横幅いっぱいまで。それ以上は横スクロールになるため止める。
    let widest = fit_scale(&metrics, viewport, &screen, MAX_ZOOM_STEP);
    assert!((widest - 1.0).abs() < 0.001, "横幅と同じ倍率: {widest}");
    let middle = fit_scale(&metrics, viewport, &screen, MAX_ZOOM_STEP / 2);
    assert!(
        fit < middle && middle < widest,
        "段階的に拡大する: {middle}"
    );
}
