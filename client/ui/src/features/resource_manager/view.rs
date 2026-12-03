use client_ui_kit::components::panel_ui;
use gpui::{Context, Render, Window, prelude::*};

use super::ResourceManagerFeature;
use super::panel_ui::{panel_state, panel_tree};

impl Render for ResourceManagerFeature {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = panel_state(&self.state);
        let entity = cx.entity();
        panel_ui(
            panel_tree(),
            &state,
            move |event, _, cx| {
                entity.update(cx, |feature, cx| feature.on_panel_action(event, cx));
            },
            cx,
        )
    }
}
