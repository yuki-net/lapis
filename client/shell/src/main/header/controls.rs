use std::f32::consts::{FRAC_PI_2, PI};

use super::*;

#[derive(Clone, Copy)]
pub(crate) enum ZonePosition {
    Left,
    Bottom,
    Right,
}

#[derive(Clone, Copy)]
pub enum PanelState {
    Open,
    Close,
}

/// Reuses the Lucide PanelLeft pair for every dock by rotating the SVG.
#[derive(IntoElement)]
pub struct PanelToggleIcon {
    position: ZonePosition,
    state: PanelState,
}

impl PanelToggleIcon {
    pub const fn new(position: ZonePosition, state: PanelState) -> Self {
        Self { position, state }
    }
}

impl gpui::RenderOnce for PanelToggleIcon {
    fn render(self, _: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let name = match self.state {
            PanelState::Open => client_ui_kit::components::IconName::PanelLeft,
            PanelState::Close => client_ui_kit::components::IconName::PanelLeftDashed,
        };
        let rotation = match self.position {
            ZonePosition::Left => 0.0,
            ZonePosition::Bottom => FRAC_PI_2,
            ZonePosition::Right => PI,
        };

        div()
            .size_4()
            .flex()
            .items_center()
            .justify_center()
            .text_color(theme::colors(cx).text_secondary)
            .child(client_ui_kit::components::Icon::new(name).with_rotation(rotation))
    }
}

pub fn open_panel_icon(position: protocol_types::extension_ui::ZonePosition) -> PanelToggleIcon {
    let position = match position {
        protocol_types::extension_ui::ZonePosition::Left => ZonePosition::Left,
        protocol_types::extension_ui::ZonePosition::Bottom => ZonePosition::Bottom,
        protocol_types::extension_ui::ZonePosition::Right => ZonePosition::Right,
        protocol_types::extension_ui::ZonePosition::Main => ZonePosition::Left,
    };
    PanelToggleIcon::new(position, PanelState::Open)
}
