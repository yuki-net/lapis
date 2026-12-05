use gpui::{Pixels, ScrollHandle};
use protocol_types::terminal::{TerminalCursor, TerminalId};

use super::*;

/// ターミナルの描画に使う寸法。フォント計測から求める。
#[derive(Clone)]
pub(crate) struct TerminalMetrics {
    pub cell_width: Pixels,
    pub row_height: Pixels,
    pub font_family: gpui::SharedString,
    pub font_size: Pixels,
}

impl TerminalMetrics {
    /// 表示だけを拡大・縮小した寸法。PTY のサイズ計算には使わない。
    pub(super) fn scaled(&self, factor: f32) -> Self {
        if !factor.is_finite() || (factor - 1.0).abs() < f32::EPSILON {
            return self.clone();
        }
        let scale = |value: Pixels| px(value.to_f64() as f32 * factor);
        Self {
            cell_width: scale(self.cell_width),
            row_height: scale(self.row_height),
            font_family: self.font_family.clone(),
            font_size: scale(self.font_size),
        }
    }
}

impl TerminalFeature {
    /// フォント計測からセル幅・行高を求める。失敗時は既定値にフォールバックする。
    pub(super) fn metrics(&self, window: &Window) -> TerminalMetrics {
        let font_family = self.font_family.clone();
        let font_size = px(self.font_size);
        let font_id = window
            .text_system()
            .resolve_font(&gpui::font(font_family.clone()));
        let cell_width = window
            .text_system()
            .advance(font_id, font_size, CELL_SAMPLE)
            .map(|size| size.width)
            .unwrap_or(px(self.font_size * 0.6));
        TerminalMetrics {
            cell_width,
            row_height: px(self.font_size * f32::from(self.line_height_percent) / 100.0),
            font_family,
            font_size,
        }
    }

    /// 表示領域の大きさから列数・行数を求める。0 のときは未確定。
    pub(super) fn desired_size(&self, size: gpui::Size<Pixels>) -> Option<(u16, u16)> {
        let metrics = self.last_metrics.as_ref()?;
        if size.width <= px(0.0) || size.height <= px(0.0) {
            return None;
        }
        let columns = (size.width.to_f64() / metrics.cell_width.to_f64()).floor() as u16;
        let rows = (size.height.to_f64() / metrics.row_height.to_f64()).floor() as u16;
        Some((columns.max(MIN_COLUMNS), rows.max(MIN_ROWS)))
    }

    /// 表示領域の大きさに合わせて PTY のサイズを更新する。
    ///
    /// 優先権のないウィンドウは PTY のサイズを変えず、全体フィットで表示する。
    pub(super) fn fit_to_viewport(&mut self, size: gpui::Size<Pixels>, cx: &mut Context<Self>) {
        if self.foreign_priority().is_some() {
            return;
        }
        let Some((columns, rows)) = self.desired_size(size) else {
            return;
        };
        let Some(id) = self.active_id() else {
            return;
        };
        // Terminal が変われば同じ寸法でも適用し直す必要がある。
        if self.last_size.as_ref() == Some(&(id.clone(), (columns, rows))) {
            return;
        }
        self.last_size = Some((id, (columns, rows)));
        self.resize(columns, rows, cx);
    }
}

/// 優先権のないウィンドウで、受け取った画面を全体表示するための倍率。
///
/// `zoom` は 0 が「全体をフィット」、`MAX_ZOOM_STEP` が「横幅いっぱい」。
/// 横幅を超えると横スクロールが必要になるため、拡大は横幅までに留める。
pub(super) fn fit_scale(
    metrics: &TerminalMetrics,
    viewport: gpui::Size<Pixels>,
    screen: &protocol_types::terminal::TerminalScreen,
    zoom: u8,
) -> f32 {
    let width = viewport.width.to_f64() as f32;
    let height = viewport.height.to_f64() as f32;
    let columns = f32::from(screen.size.columns);
    let rows = f32::from(screen.size.rows);
    if width <= 0.0 || height <= 0.0 || columns <= 0.0 || rows <= 0.0 {
        return 1.0;
    }
    let screen_width = columns * metrics.cell_width.to_f64() as f32;
    let screen_height = rows * metrics.row_height.to_f64() as f32;
    let fit = (width / screen_width).min(height / screen_height);
    let width_fit = width / screen_width;
    let step = f32::from(zoom.min(MAX_ZOOM_STEP)) / f32::from(MAX_ZOOM_STEP);
    fit + (width_fit - fit) * step
}

/// 拡大段階の上限。これ以上は横幅を超えるため、横スクロールが必要になる。
pub(crate) const MAX_ZOOM_STEP: u8 = 4;

/// trueのとき、呼出側はlayout後のframe callbackを予約する。
pub(super) fn follow_output(
    visible_output: &mut Option<Option<(TerminalId, u64)>>,
    output: Option<(TerminalId, u64)>,
    focused: bool,
    cursor_row: Option<u16>,
    handle: &ScrollHandle,
    height: Pixels,
    row_height: Pixels,
) -> bool {
    let Some(output) = output else {
        *visible_output = None;
        return false;
    };
    if visible_output.as_ref().and_then(Option::as_ref) == Some(&output) {
        return false;
    }
    *visible_output = Some(None);
    if focused && let Some(row) = cursor_row {
        if height <= px(0.0) {
            return true;
        }
        let mut offset = handle.offset();
        let top = px(f32::from(row) * row_height.to_f64() as f32);
        let bottom = top + row_height;
        if top + offset.y < px(0.0) {
            offset.y = -top;
        } else if bottom + offset.y > height {
            offset.y = height - bottom;
        }
        handle.set_offset(offset);
    }
    *visible_output = Some(Some(output));
    false
}

pub(super) fn retry_after_layout(
    visible_output: &Option<Option<(TerminalId, u64)>>,
    height: Pixels,
) -> bool {
    matches!(visible_output, Some(None)) && height > px(0.0)
}

pub(super) fn visible_row_range(
    total_rows: usize,
    visible_rows: usize,
    calculated_first: usize,
) -> std::ops::Range<usize> {
    let max_first = total_rows.saturating_sub(visible_rows);
    let first = calculated_first.min(max_first);
    let last = first
        .saturating_add(visible_rows)
        .saturating_add(OVERSCAN_ROWS)
        .min(total_rows);
    first..last
}

/// カーソル形状ごとの描画範囲。bar は幅、underline は下端の高さを変える。
pub(super) fn caret_bounds(
    origin: gpui::Point<Pixels>,
    cursor: TerminalCursor,
    cell_width: Pixels,
    row_height: Pixels,
    shape: protocol_types::settings::TerminalCaretShape,
) -> gpui::Bounds<Pixels> {
    let x = px(origin.x.to_f64() as f32 + f32::from(cursor.column) * cell_width.to_f64() as f32);
    let y = px(origin.y.to_f64() as f32 + f32::from(cursor.row) * row_height.to_f64() as f32);
    let (width, height, y) = match shape {
        protocol_types::settings::TerminalCaretShape::Block => (cell_width, row_height, y),
        protocol_types::settings::TerminalCaretShape::Bar => (
            px(f32::max(1.0, cell_width.to_f64() as f32 * 0.12)),
            row_height,
            y,
        ),
        protocol_types::settings::TerminalCaretShape::Underline => (
            cell_width,
            px(f32::max(1.0, row_height.to_f64() as f32 * 0.1)),
            px(y.to_f64() as f32 + row_height.to_f64() as f32
                - f32::max(1.0, row_height.to_f64() as f32 * 0.1)),
        ),
    };
    gpui::Bounds::new(gpui::point(x, y), gpui::size(width, height))
}
