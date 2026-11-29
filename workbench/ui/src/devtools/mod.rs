pub(crate) mod console;
mod elements;
mod inspector_controller;
mod inspector_window;
pub(crate) mod native_smoke;
pub(crate) mod network;
pub(crate) mod performance;
pub(crate) mod state;
#[cfg(test)]
mod tests;
mod tool;

use gpui::{App, DivInspectorState, Window};

pub(crate) fn init(cx: &mut App) {
    console::init(cx);
    network::init(cx);
    performance::init(cx);
    state::init(cx);
    inspector_controller::init(cx);
    cx.set_inspector_renderer(Box::new(inspector_window::render_inspector));
    cx.register_inspector_element(|id, state: &DivInspectorState, _window, cx| {
        elements::div_inspector::render_div_inspector(id, state, cx)
    });
}

pub(crate) fn toggle_devtool(window: &mut Window, cx: &mut App) -> Result<bool, String> {
    inspector_controller::InspectorController::toggle(window, cx)
}
