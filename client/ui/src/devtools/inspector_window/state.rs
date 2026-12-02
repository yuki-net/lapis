use super::*;

pub(super) fn render_state_tab(
    _inspector: &mut gpui::Inspector,
    _window: &mut Window,
    cx: &mut Context<gpui::Inspector>,
) -> Div {
    let store = crate::devtools::state::store::store(cx);
    let snapshot = store.current();
    let is_watch = store.is_watch_enabled();
    let watch_history = store.watch_history();
    let entity_id = cx.entity_id();
    let tree_scroll = InspectorController::state_tree_scroll(entity_id, cx);
    let watch_scroll = InspectorController::state_watch_scroll(entity_id, cx);

    // ツリーノード一覧。子ノードと各エントリを再帰的に表示する。
    let tree_nodes: Vec<_> = snapshot
        .as_ref()
        .map(|snap| {
            snap.nodes
                .iter()
                .map(|node| render_state_tree_node(node, 0, cx))
                .collect()
        })
        .unwrap_or_default();

    let has_watch_history = !watch_history.is_empty();
    // Watch 履歴エントリ
    let watch_entries: Vec<_> = watch_history
        .iter()
        .rev()
        .take(50)
        .enumerate()
        .map(|(i, event)| {
            let time_str = format_elapsed(event.occurred_at.elapsed().unwrap_or_default());
            let path = event.path.clone();
            let old_value = event.old_value.clone();
            let new_value = event.new_value.clone();
            div()
                .id(("watch-event", i))
                .flex()
                .items_baseline()
                .gap(px(4.))
                .text_size(px(11.))
                .font_family("Cascadia Mono")
                .child(
                    div()
                        .text_color(theme::colors(cx).text_secondary)
                        .child(time_str),
                )
                .child(div().text_color(theme::colors(cx).text_primary).child(path))
                .child(
                    div()
                        .text_color(theme::colors(cx).text_secondary)
                        .child(old_value),
                )
                .child(
                    div()
                        .text_color(theme::colors(cx).text_secondary)
                        .child("→"),
                )
                .child(
                    div()
                        .text_color(theme::colors(cx).text_primary)
                        .child(new_value),
                )
        })
        .collect();

    // Snapshot の取得時刻を表示する。描画時刻ではない。
    let updated_str = snapshot
        .as_ref()
        .map(|snap| format!("Updated: {}", format_time_of_day(snap.captured_at)))
        .unwrap_or_else(|| "No snapshot".to_string());

    div()
        .size_full()
        .min_h(px(0.))
        .min_w(px(0.))
        .flex()
        .flex_col()
        // ヘッダー
        .child(
            div()
                .id("state-header")
                .flex()
                .items_center()
                .px(tokens::spacing::SM)
                .py(px(4.))
                .gap(px(4.))
                .bg(theme::colors(cx).background_secondary)
                .border_b_1()
                .border_color(theme::colors(cx).border_default)
                .child(
                    header_button("state-snapshot", "Snapshot", cx)
                        .cursor_pointer()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let target = InspectorController::target(entity_id, cx);
                            if let Some(target) = target {
                                let _ = target.update(cx, |_, window, cx| {
                                    let snap = crate::devtools::state::snapshot::capture_state(window, cx);
                                    crate::devtools::state::store::store(cx).set_snapshot(snap);
                                });
                            }
                            cx.notify();
                        })),
                )
                .child(
                    header_button(
                        "state-watch",
                        if is_watch { "Watch: On" } else { "Watch: Off" },
                        cx,
                    )
                    .cursor_pointer()
                    .when(is_watch, |el| {
                        el.text_color(theme::colors(cx).text_dangerous)
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        crate::devtools::state::store::store(cx)
                            .set_watch_enabled(!crate::devtools::state::store::store(cx).is_watch_enabled());
                        cx.notify();
                    })),
                )
                .child(
                    header_button("state-clear", "Clear", cx)
                        .cursor_pointer()
                        .on_click(cx.listener(|_, _, _, cx| {
                            crate::devtools::state::store::store(cx).clear();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .ml_auto()
                        .text_size(px(11.))
                        .text_color(theme::colors(cx).text_secondary)
                        .child(updated_str),
                ),
        )
        // 2ペイン: ツリー | Watch 履歴
        .child(
            div()
                .id("state-content")
                .flex_1()
                .min_h(px(0.))
                .min_w(px(0.))
                .flex()
                // 左: ツリー
                .child(
                    div()
                        .id("state-tree")
                        .w(px(360.))
                        .min_w(px(220.))
                        .flex()
                        .flex_col()
                        .border_r_1()
                        .border_color(theme::colors(cx).border_default)
                        .child(
                            scroll_viewport(
                                "state-tree-scroll",
                                ScrollAxis::Both,
                                &tree_scroll,
                                div()
                                    .id("state-tree-list")
                                    .min_h(px(0.))
                                    .flex_1()
                                    .px(tokens::spacing::SM)
                                    .py(px(4.))
                                    .gap(px(1.))
                                    .children(tree_nodes)
                                    .when(snapshot.is_none(), |el| {
                                        el.child(
                                            div()
                                                .py_4()
                                                .text_size(px(12.))
                                                .text_color(theme::colors(cx).text_secondary)
                                                .child("Snapshot をクリックして状態を取得"),
                                        )
                                    }),
                                cx,
                            )
                            .min_h(px(0.))
                            .flex_1(),
                        ),
                )
                // 右: Watch 履歴
                .child(
                    div()
                        .id("state-details")
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id("state-watch-history")
                                .flex_1()
                                .min_h(px(0.))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .px(tokens::spacing::SM)
                                        .py(px(2.))
                                        .text_size(px(11.))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme::colors(cx).text_secondary)
                                        .child("Watch History"),
                                )
                                .when(has_watch_history, |el| {
                                    el.child(
                                        scroll_viewport(
                                            "state-watch-scroll",
                                            ScrollAxis::Vertical,
                                            &watch_scroll,
                                            div()
                                                .id("state-watch-list")
                                                .min_h(px(0.))
                                                .flex_1()
                                                .px(tokens::spacing::SM)
                                                .py(px(2.))
                                                .gap(px(1.))
                                                .children(watch_entries),
                                            cx,
                                        )
                                        .min_h(px(0.))
                                        .flex_1(),
                                    )
                                })
                                .when(!has_watch_history, |el| {
                                    el.child(
                                        div()
                                            .px(tokens::spacing::SM)
                                            .py(px(4.))
                                            .text_size(px(12.))
                                            .text_color(theme::colors(cx).text_secondary)
                                            .child(
                                                "Watch を On にして Snapshot を取得すると、変更履歴がここに表示されます",
                                            ),
                                    )
                                }),
                        ),
                ),
        )
}

pub(super) fn render_state_tree_node(node: &StateNode, depth: usize, cx: &gpui::App) -> Div {
    let indent = depth * 14;
    let mut container = div().flex().flex_col().gap(px(1.)).child(
        div()
            .flex()
            .items_center()
            .py(px(1.))
            .pl(px(indent as f32))
            .text_size(px(12.))
            .font_family("Cascadia Mono")
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme::colors(cx).text_primary)
            .child(node.name.clone()),
    );
    for entry in &node.entries {
        container = container.child(render_state_entry(entry, depth + 1, cx));
    }
    for child in &node.children {
        container = container.child(render_state_tree_node(child, depth + 1, cx));
    }
    container
}

pub(super) fn render_state_entry(entry: &StateEntry, depth: usize, cx: &gpui::App) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap(px(4.))
        .pl(px((depth * 14) as f32))
        .text_size(px(11.))
        .font_family("Cascadia Mono")
        .child(
            div()
                .text_color(theme::colors(cx).text_secondary)
                .child(format!("{}:", entry.key)),
        )
        .child(
            div()
                .text_color(theme::colors(cx).text_primary)
                .child(entry.value.clone()),
        )
}

/// Duration を MM:SS.mmm 形式で表示する。
pub(super) fn format_elapsed(duration: Duration) -> String {
    format!(
        "{:02}:{:02}.{:03}",
        (duration.as_secs() % 3_600) / 60,
        duration.as_secs() % 60,
        duration.subsec_millis()
    )
}

/// SystemTime を UTC の HH:MM:SS 形式で表示する。
pub(super) fn format_time_of_day(time: SystemTime) -> String {
    time.duration_since(UNIX_EPOCH)
        .map(|duration| {
            let secs = duration.as_secs() % 86_400;
            format!(
                "{:02}:{:02}:{:02}",
                secs / 3_600,
                (secs % 3_600) / 60,
                secs % 60
            )
        })
        .unwrap_or_else(|_| "unknown".to_string())
}
