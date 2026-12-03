use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{AnyElement, Context, Div, Inspector, IntoElement, Window, div, prelude::*, px};

use crate::components::{
    ScrollAxis, ScrollState, header_button, panel_header, panel_surface, scroll_surface,
    scroll_viewport,
};
use client_ui_kit::{theme, tokens};

use super::console::entry::{DiagnosticLevel, DiagnosticLogEntry};
use super::console::store::store;
use super::elements::tree_view::{render_active_summary, render_tree};
use super::inspector_controller::InspectorController;
use super::state::snapshot::{StateEntry, StateNode};
use super::tool::DevToolTab;

mod elements;
mod network;
mod state;

use elements::{render_console_tab, render_elements_tab};
use network::{render_network_tab, render_performance_tab};
use state::render_state_tab;

pub(super) fn render_inspector(
    inspector: &mut Inspector,
    window: &mut Window,
    cx: &mut Context<Inspector>,
) -> AnyElement {
    let entity = cx.entity_id();
    let active_tab = InspectorController::active_tab(entity, cx);
    let content_scroll = InspectorController::content_scroll(entity, cx);

    // DevToolタブバー
    let tab_bar = div()
        .id("devtool-tab-bar")
        .flex()
        .items_center()
        .px(tokens::spacing::SM)
        .py(px(4.))
        .gap(px(2.))
        .bg(theme::colors(cx).background_secondary)
        .border_b_1()
        .border_color(theme::colors(cx).border_default)
        .children(DevToolTab::all().iter().enumerate().map(|(index, tab)| {
            let is_active = *tab == active_tab;
            let tab_label = tab.title();
            div()
                .id(("devtool-tab", index))
                .px(tokens::spacing::MD)
                .py(px(4.))
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(px(12.))
                .font_weight(if is_active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .when(is_active, |el| {
                    el.bg(theme::colors(cx).button_background_selected)
                        .text_color(theme::colors(cx).text_primary)
                })
                .when(!is_active, |el| {
                    el.text_color(theme::colors(cx).text_secondary)
                })
                .when(!is_active, |el| {
                    el.bg(theme::colors(cx).button_background_hover)
                })
                .child(tab_label)
                .on_click(cx.listener(move |_, _, _, cx| {
                    InspectorController::set_active_tab(*tab, entity, cx);
                    cx.notify();
                }))
        }));

    // タブコンテンツ
    let tab_content = match active_tab {
        DevToolTab::Elements => render_elements_tab(inspector, window, cx, &content_scroll),
        DevToolTab::Console => render_console_tab(inspector, window, cx),
        DevToolTab::Network => render_network_tab(cx),
        DevToolTab::Performance => render_performance_tab(cx),
        DevToolTab::State => render_state_tab(inspector, window, cx),
    };

    div()
        .size_full()
        .flex()
        .flex_col()
        .bg(theme::colors(cx).background_primary)
        .text_color(theme::colors(cx).text_primary)
        .child(crate::window_host::chrome::title_bar(
            div()
                .id("inspector-title")
                .h_full()
                .flex_1()
                .flex()
                .items_center()
                .px_3()
                .child("Snowfairy DevTool"),
            |_, window, _| window.remove_window(),
            cx,
        ))
        .child(tab_bar)
        .child(
            div()
                .id("devtool-content")
                .min_h(px(0.))
                .flex_1()
                .child(tab_content),
        )
        .into_any_element()
}
