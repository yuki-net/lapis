//! PanelUi で組み立てた共通ダイアログ。
//!
//! 機能は [`DialogRequest`] を渡してこの Entity を作り、[`DialogResult`] を
//! 購読する。入力欄は `SearchInput` が編集状態を所有し、確定時に要求と同じ
//! `request_id` を持つ結果を 1 回だけ返す。

use std::collections::BTreeMap;

use gpui::{
    Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, Render,
    Window, div, prelude::*, px,
};
use protocol_types::extension_ui::{
    DIALOG_ACTION_CANCEL, DIALOG_ACTION_CONFIRM, DialogOutcome, DialogRequest, DialogResult,
    DialogValues, PanelUi, UiActionEvent, UiNodeId, UiState,
};

use super::{PanelUiInputs, panel_ui_with_inputs};
use crate::components::{SearchInput, SurfaceVariant, floating_panel};
use crate::theme;

pub struct PanelDialog {
    request: DialogRequest,
    ui: PanelUi,
    ui_state: UiState,
    inputs: BTreeMap<String, Entity<SearchInput>>,
    focus: FocusHandle,
    focused_once: bool,
    finished: bool,
}

impl EventEmitter<DialogResult> for PanelDialog {}

impl Focusable for PanelDialog {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PanelDialog {
    pub fn new(request: DialogRequest, cx: &mut Context<Self>) -> Self {
        let mut inputs = BTreeMap::new();
        for field in &request.fields {
            let placeholder = field.placeholder.clone().unwrap_or_default();
            let input = cx.new(|cx| SearchInput::new(&placeholder, cx));
            if !field.value.is_empty() {
                let value = field.value.clone();
                input.update(cx, |input, cx| input.set_text(value, cx));
            }
            inputs.insert(field.key.clone(), input);
        }
        Self {
            ui: request.panel_ui(),
            ui_state: UiState::new(),
            request,
            inputs,
            focus: cx.focus_handle(),
            focused_once: false,
            finished: false,
        }
    }

    pub fn request(&self) -> &DialogRequest {
        &self.request
    }

    /// 入力欄の現在値を差し替える。IME の編集は `SearchInput` が所有する。
    pub fn set_field_value(&mut self, key: &str, value: impl Into<String>, cx: &mut Context<Self>) {
        if let Some(input) = self.inputs.get(key) {
            input.update(cx, |input, cx| input.set_text(value.into(), cx));
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.finished {
            return;
        }
        let mut values = DialogValues::new();
        for field in &self.request.fields {
            if let Some(input) = self.inputs.get(&field.key) {
                values.insert(field.key.clone(), input.read(cx).text().to_owned());
            }
        }
        self.finish(DialogOutcome::Confirmed(values), cx);
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !self.finished {
            self.finish(DialogOutcome::Cancelled, cx);
        }
    }

    fn finish(&mut self, outcome: DialogOutcome, cx: &mut Context<Self>) {
        self.finished = true;
        cx.emit(DialogResult {
            request_id: self.request.id.clone(),
            outcome,
        });
        cx.notify();
    }

    fn on_action(&mut self, event: UiActionEvent, cx: &mut Context<Self>) {
        match event.action.as_str() {
            DIALOG_ACTION_CONFIRM => self.confirm(cx),
            DIALOG_ACTION_CANCEL => self.cancel(cx),
            _ => {}
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        // 文字入力は Window::dispatch_keystroke が focused field の input handler
        // へ届ける。ここで止めると文字が入力されない。
        let text_input = !(keystroke.modifiers.control
            || keystroke.modifiers.alt
            || keystroke.modifiers.function
            || keystroke.modifiers.platform)
            && keystroke.key != "enter"
            && keystroke.key != "tab"
            && (keystroke.key_char.is_some() || keystroke.is_ime_in_progress());
        if text_input {
            return;
        }
        if !(keystroke.modifiers.control
            || keystroke.modifiers.alt
            || keystroke.modifiers.shift
            || keystroke.modifiers.platform
            || keystroke.modifiers.function)
        {
            match keystroke.key.as_str() {
                "escape" => self.cancel(cx),
                "enter" => self.confirm(cx),
                _ => {}
            }
        }
        // 文字以外のキーはモーダル内で消費し、背後の Terminal 等へ渡さない。
        cx.stop_propagation();
    }

    fn input_nodes(&self) -> PanelUiInputs {
        let mut nodes = PanelUiInputs::new();
        for field in &self.request.fields {
            if let Some(input) = self.inputs.get(&field.key) {
                nodes.insert(
                    UiNodeId::new(self.request.field_node_id(&field.key)),
                    input.clone(),
                );
            }
        }
        nodes
    }
}

impl Render for PanelDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.finished {
            return div().into_any_element();
        }
        if !self.focused_once {
            self.focused_once = true;
            if let Some(input) = self.inputs.values().next() {
                let focus = input.read(cx).focus_handle(cx);
                crate::gpui_compat::focus(window, &focus, cx);
            } else {
                crate::gpui_compat::focus(window, &self.focus, cx);
            }
        }
        let inputs = self.input_nodes();
        let entity = cx.entity();
        let body = panel_ui_with_inputs(
            &self.ui,
            &self.ui_state,
            &inputs,
            move |event: UiActionEvent, _: &mut Window, cx: &mut gpui::App| {
                entity.update(cx, |dialog, cx| dialog.on_action(event.clone(), cx));
            },
            cx,
        );
        let backdrop = cx.entity();
        let overlay_id = format!("{}.overlay", self.request.node_id());
        let card_id = gpui::ElementId::Name(format!("{}.card", self.request.node_id()).into());
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x00000066))
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                backdrop.update(cx, |dialog, cx| dialog.cancel(cx));
            })
            .child(
                floating_panel(card_id, SurfaceVariant::Menu, cx)
                    .track_focus(&self.focus)
                    .key_context("PanelDialog")
                    .on_key_down(cx.listener(Self::key_down))
                    .w(px(380.0))
                    .max_w(px(520.0))
                    .text_color(theme::colors(cx).text_primary)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(body),
            )
            .debug_selector(move || overlay_id)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{
        AppContext, Entity, Focusable, Modifiers, Render, Subscription, TestAppContext,
        VisualTestContext, div, prelude::*,
    };
    use protocol_types::extension_ui::DialogField;

    use super::*;

    struct Observer {
        _subscription: Subscription,
    }

    impl Render for Observer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    struct Fixture {
        dialog: Entity<PanelDialog>,
        results: Rc<RefCell<Vec<DialogResult>>>,
        _observer: Entity<Observer>,
    }

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.dialog.clone())
        }
    }

    fn open_dialog(
        cx: &mut TestAppContext,
        request: DialogRequest,
    ) -> (Entity<Fixture>, &mut VisualTestContext) {
        cx.update(|cx| {
            crate::theme::init(
                &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
                None,
                cx,
            )
        });
        cx.add_window_view(|_, cx| {
            let dialog = cx.new(|cx| PanelDialog::new(request, cx));
            let results = Rc::new(RefCell::new(Vec::new()));
            let collected = results.clone();
            let observed = dialog.clone();
            let observer = cx.new(|cx| {
                let subscription = cx.subscribe(
                    &observed,
                    move |_: &mut Observer, _, result: &DialogResult, _| {
                        collected.borrow_mut().push(result.clone());
                    },
                );
                Observer {
                    _subscription: subscription,
                }
            });
            Fixture {
                dialog,
                results,
                _observer: observer,
            }
        })
    }

    fn draw(visual: &mut VisualTestContext) {
        visual.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear();
        });
    }

    #[gpui::test]
    fn confirm_button_returns_input_values_with_the_request_id(cx: &mut TestAppContext) {
        let request = DialogRequest::new("dev.example.rename", "Rename", "OK")
            .cancel("Cancel")
            .field(DialogField::new("name", "Name"));
        let (fixture, visual) = open_dialog(cx, request);
        fixture.update(&mut *visual, |fixture, cx| {
            fixture.dialog.update(cx, |dialog, cx| {
                dialog.set_field_value("name", "new name", cx)
            });
        });
        draw(&mut *visual);
        let button = visual
            .debug_bounds("snowfairy.core.dialog.dev.example.rename.confirm")
            .expect("confirm button must be drawn");
        visual.simulate_click(button.center(), Modifiers::none());
        visual.run_until_parked();
        let results = fixture.read_with(&*visual, |fixture, _| fixture.results.borrow().clone());
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].request_id, "dev.example.rename");
        let DialogOutcome::Confirmed(values) = &results[0].outcome else {
            panic!("confirm must produce a confirmed result");
        };
        assert_eq!(values.get("name"), Some("new name"));
    }

    #[gpui::test]
    fn typed_text_reaches_the_focused_field_through_dispatch_keystroke(cx: &mut TestAppContext) {
        let request = DialogRequest::new("dev.example.typing", "Rename", "OK")
            .cancel("Cancel")
            .field(DialogField::new("name", "Name"));
        let (fixture, visual) = open_dialog(cx, request);
        draw(&mut *visual);
        visual.simulate_input("ab");
        visual.run_until_parked();
        let button = visual
            .debug_bounds("snowfairy.core.dialog.dev.example.typing.confirm")
            .expect("confirm button must be drawn");
        visual.simulate_click(button.center(), Modifiers::none());
        visual.run_until_parked();
        let results = fixture.read_with(&*visual, |fixture, _| fixture.results.borrow().clone());
        assert_eq!(results.len(), 1);
        let DialogOutcome::Confirmed(values) = &results[0].outcome else {
            panic!("confirm must produce a confirmed result");
        };
        assert_eq!(values.get("name"), Some("ab"));
    }

    #[gpui::test]
    fn backdrop_click_cancels_the_dialog(cx: &mut TestAppContext) {
        let request =
            DialogRequest::new("dev.example.backdrop", "Delete?", "Delete").cancel("Cancel");
        let (fixture, visual) = open_dialog(cx, request);
        draw(&mut *visual);
        let overlay = visual
            .debug_bounds("snowfairy.core.dialog.dev.example.backdrop.overlay")
            .expect("overlay must be drawn");
        visual.simulate_click(
            overlay.origin + gpui::point(px(4.0), px(4.0)),
            Modifiers::none(),
        );
        visual.run_until_parked();
        let results = fixture.read_with(&*visual, |fixture, _| fixture.results.borrow().clone());
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].outcome, DialogOutcome::Cancelled);
    }

    #[gpui::test]
    fn cancel_button_returns_a_cancelled_result(cx: &mut TestAppContext) {
        let request =
            DialogRequest::new("dev.example.delete", "Delete?", "Delete").cancel("Cancel");
        let (fixture, visual) = open_dialog(cx, request);
        draw(&mut *visual);
        let button = visual
            .debug_bounds("snowfairy.core.dialog.dev.example.delete.cancel")
            .expect("cancel button must be drawn");
        visual.simulate_click(button.center(), Modifiers::none());
        visual.run_until_parked();
        let results = fixture.read_with(&*visual, |fixture, _| fixture.results.borrow().clone());
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].outcome, DialogOutcome::Cancelled);
    }

    #[gpui::test]
    fn escape_cancels_and_enter_confirms(cx: &mut TestAppContext) {
        let request = DialogRequest::new("dev.example.escape", "Continue?", "OK").cancel("Cancel");
        let (fixture, visual) = open_dialog(cx, request);
        draw(&mut *visual);
        visual.update(|window, cx| {
            let focus = fixture.read(cx).dialog.read(cx).focus_handle(cx);
            window.focus(&focus);
        });
        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert_eq!(
            fixture.read_with(&*visual, |fixture, _| fixture.results.borrow().clone()),
            vec![DialogResult {
                request_id: "dev.example.escape".into(),
                outcome: DialogOutcome::Cancelled,
            }]
        );

        let request = DialogRequest::new("dev.example.enter", "Continue?", "OK").cancel("Cancel");
        let (fixture, visual) = open_dialog(cx, request);
        draw(&mut *visual);
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        let results = fixture.read_with(&*visual, |fixture, _| fixture.results.borrow().clone());
        assert_eq!(results.len(), 1);
        assert!(matches!(results[0].outcome, DialogOutcome::Confirmed(_)));
    }

    #[gpui::test]
    fn dialog_renders_through_the_shared_panel_renderer(cx: &mut TestAppContext) {
        let request = DialogRequest::new("dev.example.render", "Render", "OK")
            .message("Body")
            .cancel("Cancel")
            .field(DialogField::new("name", "Name"));
        let (_fixture, visual) = open_dialog(cx, request);
        draw(&mut *visual);
        assert!(
            visual
                .debug_bounds("snowfairy.core.dialog.dev.example.render.title")
                .is_some()
        );
        assert!(
            visual
                .debug_bounds("snowfairy.core.dialog.dev.example.render.field.name")
                .is_some()
        );
        assert!(
            visual
                .debug_bounds("snowfairy.core.dialog.dev.example.render")
                .is_some()
        );
    }
}
