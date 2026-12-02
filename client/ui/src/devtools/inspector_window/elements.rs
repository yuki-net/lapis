use super::state::format_time_of_day;
use super::*;

pub(super) fn render_elements_tab(
    inspector: &mut Inspector,
    window: &mut Window,
    cx: &mut Context<Inspector>,
    content_scroll: &ScrollState,
) -> Div {
    let details_header = panel_header()
        .id("inspector-details-header")
        .px(tokens::spacing::SM)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .child("Element details"),
        )
        .child(
            header_button("inspector-refresh", "Refresh", cx)
                .cursor_pointer()
                .on_click(cx.listener(|_, _, _, cx| {
                    InspectorController::defer(cx, InspectorController::refresh_target);
                })),
        )
        .child(
            header_button("inspector-pick", "Pick element", cx)
                .cursor_pointer()
                .when(inspector.is_picking(), |button| {
                    button.bg(theme::colors(cx).button_background_selected)
                })
                .on_click(cx.listener(|inspector, _, window, cx| {
                    inspector.start_picking();
                    window.refresh();
                    cx.notify();
                    InspectorController::defer(cx, InspectorController::repaint_target);
                })),
        );
    div()
        .size_full()
        .flex()
        .p(tokens::spacing::GAP)
        .gap(tokens::spacing::GAP)
        .child(
            panel_surface(cx)
                .id("inspector-tree-island")
                .w(tokens::size::SIDE_PANEL_WIDTH)
                .flex_none()
                .child(render_tree(inspector, cx)),
        )
        .child(
            panel_surface(cx)
                .id("inspector-details-island")
                .flex_1()
                .child(details_header)
                .child(
                    scroll_viewport(
                        "inspector-content",
                        ScrollAxis::Both,
                        content_scroll,
                        div()
                            .p_3()
                            .when_some(render_active_summary(inspector, cx), |element, summary| {
                                element.child(summary)
                            })
                            .children(inspector.render_inspector_states(window, cx)),
                        cx,
                    )
                    .min_w(px(0.))
                    .min_h(px(0.))
                    .flex_1(),
                ),
        )
}

pub(super) fn render_console_tab(
    _inspector: &mut Inspector,
    _window: &mut Window,
    cx: &mut Context<Inspector>,
) -> Div {
    let entity = cx.entity_id();
    let entries = store(cx).entries();
    let scroll = InspectorController::console_scroll(entity, cx);
    let list = InspectorController::console_list(entity, cx);
    let entry_count = entries.len();
    let wheel_state = scroll.clone();
    let entry_list = gpui::uniform_list("console-entry-list", entry_count, move |range, _, cx| {
        range
            .map(|index| render_console_entry(index, entries[index].as_ref(), cx))
            .collect::<Vec<_>>()
    })
    .size_full()
    .track_scroll(list)
    .on_scroll_wheel(move |_, _, _| wheel_state.reveal());

    div()
        .size_full()
        .min_h(px(0.))
        .min_w(px(0.))
        .flex()
        .flex_col()
        .child(
            div()
                .id("console-filter-bar")
                .flex()
                .items_center()
                .px(tokens::spacing::SM)
                .py(px(4.))
                .gap(px(4.))
                .bg(theme::colors(cx).background_secondary)
                .border_b_1()
                .border_color(theme::colors(cx).border_default)
                .child(
                    div()
                        .px(tokens::spacing::SM)
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(theme::colors(cx).button_background_hover)
                        .text_size(px(11.))
                        .child("Source: All"),
                )
                .child(
                    div()
                        .px(tokens::spacing::SM)
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(theme::colors(cx).button_background_hover)
                        .text_size(px(11.))
                        .child("Level: All"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .px(tokens::spacing::SM)
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(theme::colors(cx).button_background_hover)
                        .text_size(px(11.))
                        .child("Filter..."),
                )
                .child(
                    header_button("console-clear", "Clear", cx)
                        .cursor_pointer()
                        .on_click(cx.listener(|_, _, _, cx| {
                            store(cx).clear();
                            cx.notify();
                        })),
                ),
        )
        .child(
            scroll_surface(ScrollAxis::Vertical, &scroll, entry_list, cx)
                .min_h(px(0.))
                .min_w(px(0.))
                .flex_1(),
        )
}

pub(super) fn render_console_entry(
    index: usize,
    entry: &DiagnosticLogEntry,
    cx: &gpui::App,
) -> gpui::Stateful<Div> {
    let level_color = match entry.level {
        DiagnosticLevel::Error => theme::colors(cx).text_dangerous,
        DiagnosticLevel::Warn => theme::colors(cx).text_warning,
        DiagnosticLevel::Info => theme::colors(cx).text_primary,
        DiagnosticLevel::Debug => theme::colors(cx).text_secondary,
        DiagnosticLevel::Trace => theme::colors(cx).text_secondary,
    };
    let fields = entry
        .fields
        .as_object()
        .filter(|fields| !fields.is_empty())
        .map(|_| entry.fields.to_string())
        .unwrap_or_default();
    let message = if fields.is_empty() {
        entry.message.clone()
    } else {
        format!("{} {}", entry.message, fields)
    };
    div()
        .id(("console-entry", index))
        .h(px(22.))
        .flex()
        .items_center()
        .px(tokens::spacing::SM)
        .gap(px(6.))
        .text_size(px(12.))
        .font_family("Cascadia Mono")
        .child(
            div()
                .text_color(theme::colors(cx).text_secondary)
                .w(px(36.))
                .child(entry.sequence.to_string()),
        )
        .child(
            div()
                .text_color(level_color)
                .child(format_time_of_day(entry.occurred_at)),
        )
        .child(
            div()
                .text_color(level_color)
                .w(px(45.))
                .child(entry.level.title()),
        )
        .child(
            div()
                .text_color(theme::colors(cx).text_secondary)
                .w(px(60.))
                .child(entry.source.title()),
        )
        .child(
            div()
                .text_color(theme::colors(cx).text_secondary)
                .w(px(120.))
                .truncate()
                .child(entry.target.clone()),
        )
        .child(div().flex_1().min_w(px(0.)).truncate().child(message))
}
