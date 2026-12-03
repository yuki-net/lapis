//! パネル内モーダルダイアログのキー隔離を検証する。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use client_terminal_state::TerminalSession;
use gpui::{Focusable, Modifiers, MouseButton, TestAppContext, px};
use protocol_types::editor_core::ConversationId;
use protocol_types::terminal::{
    TerminalBackend, TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalSize,
    TerminalSnapshot, TerminalStatus,
};

use crate::TerminalFeature;

#[derive(Default)]
struct StubBackend {
    inputs: AtomicUsize,
}

impl TerminalBackend for StubBackend {
    fn start(&self, _: &Path, _: u16, _: u16) -> Result<TerminalId, TerminalError> {
        Ok(TerminalId::new("terminal-0"))
    }

    fn input(&self, _: &TerminalId, _: &TerminalInput) -> Result<(), TerminalError> {
        self.inputs.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
        Ok(())
    }

    fn drain(&self, _: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        Ok(Vec::new())
    }

    fn terminate(&self, _: &TerminalId) -> Result<(), TerminalError> {
        Ok(())
    }
}

fn snapshot() -> TerminalSnapshot {
    TerminalSnapshot::empty(
        TerminalId::new("terminal-0"),
        "workspace".into(),
        TerminalStatus::Running,
        TerminalSize::new(80, 24),
    )
}

#[gpui::test]
fn dialog_consumes_ctrl_c_before_the_terminal(cx: &mut TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let backend = Arc::new(StubBackend::default());
    let (feature, visual) = cx.add_window_view(|_, cx| {
        TerminalFeature::test_new(
            TerminalSession::new(backend.clone()),
            Some("workspace".into()),
            ConversationId::new("task-a"),
            cx,
        )
    });
    feature.update(visual, |feature, cx| {
        feature.terminals.push(snapshot());
        feature.selected = Some(TerminalId::new("terminal-0"));
        feature.confirm_terminate(cx);
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
        let dialog = feature
            .read(cx)
            .dialog
            .clone()
            .expect("dialog must be open");
        let focus = dialog.read(cx).focus_handle(cx);
        client_ui_kit::gpui_compat::focus(window, &focus, cx);
    });
    visual.simulate_keystrokes("ctrl-c");
    visual.run_until_parked();

    assert_eq!(
        backend.inputs.load(Ordering::Relaxed),
        0,
        "Ctrl+C must not reach the terminal while the dialog is open"
    );
    feature.read_with(visual, |feature, _| {
        assert!(feature.dialog.is_some(), "Ctrl+C must not close the dialog");
    });
}

#[gpui::test]
fn right_click_outside_the_dialog_does_not_open_the_terminal_menu(cx: &mut TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let backend = Arc::new(StubBackend::default());
    let (feature, visual) = cx.add_window_view(|_, cx| {
        TerminalFeature::test_new(
            TerminalSession::new(backend.clone()),
            Some("workspace".into()),
            ConversationId::new("task-a"),
            cx,
        )
    });
    feature.update(visual, |feature, cx| {
        feature.terminals.push(snapshot());
        feature.selected = Some(TerminalId::new("terminal-0"));
        feature.confirm_terminate(cx);
        cx.notify();
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    let output = visual
        .debug_bounds("terminal-output")
        .expect("terminal output must be drawn");
    let point = gpui::point(output.left() + px(4.0), output.bottom() - px(4.0));
    visual.simulate_mouse_down(point, MouseButton::Right, Modifiers::none());
    visual.simulate_mouse_up(point, MouseButton::Right, Modifiers::none());
    visual.run_until_parked();

    feature.read_with(visual, |feature, _| {
        assert!(
            feature.context_menu.is_none(),
            "the backdrop must block right clicks from reaching the terminal"
        );
    });
}
