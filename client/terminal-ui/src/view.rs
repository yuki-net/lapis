use super::TerminalFeature;
use super::canvas::{TerminalColors, TerminalElement};
use client_ui_kit::{
    components::{ScrollAxis, action_button, scroll_viewport},
    theme,
};
use gpui::{Context, Render, Window, canvas, div, point, prelude::*, px};

/// セル幅を決めるサンプル文字。
const CELL_SAMPLE: char = 'M';
/// レイアウト幅から列数を決めるときの最小列数。
const MIN_COLUMNS: u16 = 20;
/// レイアウト幅から行数を決めるときの最小行数。
const MIN_ROWS: u16 = 5;
/// 画面外の行を余分に描画してスクロールのちらつきを抑える。
const OVERSCAN_ROWS: usize = 2;

impl Render for TerminalFeature {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // この frame の描画で出力の変更を消費したことにする。
        self.pending_output_render = false;
        // ダイアログを閉じたら Terminal へ focus を戻す。
        if self.dialog.is_none() && self.dialog_terminal.is_some() {
            self.dialog_terminal = None;
            client_ui_kit::gpui_compat::focus(window, &self.focus, cx);
        }
        let active = self.active_id();
        let metrics = self.metrics(window);
        // visible_outputの更新に必要な値だけを先に取得
        let screen_for_cursor = self.active_screen().map(|s| {
            let mut cursor = s.cursor;
            cursor.row = cursor
                .row
                .saturating_add(u16::try_from(s.scrollback.len()).unwrap_or(u16::MAX));
            cursor
        });
        let total_rows = self
            .active_screen()
            .map(|s| s.scrollback.len() + s.rows.len())
            .unwrap_or(0);

        let output = self
            .terminals
            .iter()
            .find(|terminal| Some(&terminal.id) == active.as_ref())
            .map(|terminal| (terminal.id.clone(), terminal.revision));

        let handle = self.scroll.handle();
        if follow_output(
            &mut self.visible_output,
            output,
            self.focus.is_focused(window),
            screen_for_cursor.map(|cursor| cursor.row),
            &handle,
            handle.bounds().size.height,
            metrics.row_height,
        ) {
            // 今frameのlayoutを待ち、表示可能になったときだけ次のrenderを起こす。
            cx.on_next_frame(window, |feature, _, cx| {
                if retry_after_layout(
                    &feature.visible_output,
                    feature.scroll.handle().bounds().size.height,
                ) {
                    cx.notify();
                }
            });
        }

        let visible_range = if total_rows > 0 {
            let handle = self.scroll.handle();
            let height = handle.bounds().size.height;
            let offset = handle.offset();

            if height > px(0.0) {
                let visible_rows = (height.to_f64() / metrics.row_height.to_f64()).ceil() as usize;
                let first_visible =
                    ((-offset.y).to_f64() / metrics.row_height.to_f64()).floor() as usize;
                visible_row_range(total_rows, visible_rows, first_visible)
            } else {
                let fallback_visible = self.active_screen().map(|s| s.rows.len()).unwrap_or(24);
                (total_rows.saturating_sub(fallback_visible))..total_rows
            }
        } else {
            0..0
        };

        let top_spacer_height = px(visible_range.start as f32 * metrics.row_height.to_f64() as f32);
        let bottom_spacer_height = if visible_range.end < total_rows {
            px((total_rows - visible_range.end) as f32 * metrics.row_height.to_f64() as f32)
        } else {
            px(0.0)
        };

        let cursor = screen_for_cursor;
        let caret_shape = self.caret_shape;
        let entity = cx.entity();
        let colors = theme::colors(cx);
        let terminal_element = TerminalElement {
            feature: entity.clone(),
            metrics: metrics.clone(),
            range: visible_range.clone(),
            colors: TerminalColors {
                foreground: colors.text_primary,
                background: colors.background_primary,
            },
        };
        let focus = self.focus.clone();
        // 表示領域に合わせて PTY のサイズを追従させる。layout 確定後の次フレームで反映する。
        self.last_metrics = Some(metrics.clone());
        let viewport = self.scroll.handle().bounds().size;
        let desired = self.desired_size(viewport);
        if let Some(size) = desired {
            // 初回起動をこのサイズで行えるよう、確定した表示領域を記録する。
            self.pending_size = Some(size);
            if self.pending_auto_start {
                // 起動判断より先にサイズを確定させる。次フレームで保留中の起動を実行する。
                cx.on_next_frame(window, |feature, _, cx| feature.ensure_auto_start(cx));
            }
        }
        if let Some(size) = desired
            && let Some(id) = self.active_id()
            && self.last_size.as_ref() != Some(&(id, size))
        {
            cx.on_next_frame(window, move |feature, _, cx| {
                feature.fit_to_viewport(viewport, cx);
            });
        }
        let cell_width = metrics.cell_width;
        let row_height = metrics.row_height;
        // 非 owner のときだけ操作権の案内を出す。自分が owner なら何も出さない。
        let owner_notice = self.owner_notice();
        // タブは1セッションだけを持つ。複数セッションの一覧は出さない。
        let active_status = active.as_ref().and_then(|id| {
            self.terminals
                .iter()
                .find(|terminal| &terminal.id == id)
                .map(|terminal| terminal.status)
        });
        let discovered = self.discovered.clone();
        let context_open = self.context_menu;
        let context_anchor = self.context_anchor;
        let fonts = metrics.font_family.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(Self::key_down))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .border_b_1()
                    .border_color(theme::colors(cx).border_default)
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.0))
                            .text_color(theme::colors(cx).text_secondary)
                            .child(match active_status {
                                Some(status) => status_label(status).to_owned(),
                                None => "ターミナル".to_owned(),
                            }),
                    )
                    .child(div().flex_1())
                    .when_some(owner_notice, |el, (notice, paused, takeover)| {
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(theme::colors(cx).text_warning)
                                        .child(notice),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(theme::colors(cx).text_secondary)
                                        .child(paused),
                                )
                                .child(
                                    action_button(takeover, true, cx)
                                        .debug_selector(|| "terminal-takeover".into())
                                        .on_click(cx.listener(|this, _, _, cx| this.take_over(cx))),
                                ),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(theme::colors(cx).text_tertiary)
                            .child(self.message.clone()),
                    ),
            )
            .child(
                scroll_viewport(
                    "terminal-output",
                    ScrollAxis::Both,
                    &self.scroll,
                    div()
                        .relative()
                        .size_full()
                        .font_family(fonts)
                        .text_size(px(13.0))
                        .line_height(row_height)
                        .text_color(theme::colors(cx).text_primary)
                        .on_mouse_down(
                            gpui::MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                client_ui_kit::gpui_compat::focus(window, &this.focus, cx)
                            }),
                        )
                        .on_mouse_down(
                            gpui::MouseButton::Right,
                            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                this.open_menu(Some(point(event.position.x, event.position.y)), cx);
                            }),
                        )
                        .when(top_spacer_height > px(0.0), |el| {
                            el.child(div().h(top_spacer_height))
                        })
                        .child(terminal_element)
                        .when(bottom_spacer_height > px(0.0), |el| {
                            el.child(div().h(bottom_spacer_height))
                        })
                        .child(
                            canvas(
                                move |_, _, _| (),
                                move |bounds, _, window, cx| {
                                    window.handle_input(
                                        &focus,
                                        gpui::ElementInputHandler::new(bounds, entity.clone()),
                                        cx,
                                    );
                                    if focus.is_focused(window)
                                        && cursor.is_some_and(|cursor| cursor.visible)
                                    {
                                        let cursor = cursor.expect("cursor is visible");
                                        window.paint_quad(gpui::fill(
                                            caret_bounds(
                                                bounds.origin,
                                                cursor,
                                                cell_width,
                                                row_height,
                                                caret_shape,
                                            ),
                                            theme::colors(cx).editor_caret,
                                        ));
                                    }
                                },
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        ),
                    cx,
                )
                .debug_selector(|| "terminal-output".into())
                .flex_1(),
            )
            .when(!self.marked.is_empty(), |view| {
                view.child(self.marked.clone())
            })
            .when_some(
                context_open.filter(|_| context_anchor.is_some()),
                |view, _| {
                    let anchor = context_anchor.unwrap_or_else(|| point(px(0.0), px(0.0)));
                    view.child(self.render_context_menu(anchor, discovered, window, cx))
                },
            )
            .when_some(self.dialog.clone(), |view, dialog| view.child(dialog))
    }
}

mod menu;
mod metrics;

use self::menu::status_label;
pub(super) use self::metrics::TerminalMetrics;
use self::metrics::*;

#[cfg(test)]
mod tests;
