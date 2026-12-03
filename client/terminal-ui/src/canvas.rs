use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, Element, ElementId, Entity, GlobalElementId, Hsla, InspectorElementId, LayoutId,
    PaintQuad, Pixels, Point, ShapedLine, SharedString, Style, TextRun, UnderlineStyle, Window,
    fill, point, px, relative, size,
};
use protocol_types::terminal::TerminalRow;

use super::TerminalFeature;
use super::view::TerminalMetrics;

mod colors;
use self::colors::*;

/// キャッシュする shaped line の総数。超えたら丸ごと捨てて作り直す。
const MAX_CACHED_SHAPED_LINES: usize = 8_192;
/// 下線の太さ。従来の `underline()` と同じ見た目に寄せる。
const UNDERLINE_THICKNESS: Pixels = px(1.0);
/// セル境界と glyph 位置の一致判定に使う許容差。
const CELL_ALIGNMENT_TOLERANCE: f32 = 0.01;

/// 端末のセル描画に使う既定色。テーマ変更はキーに含まれるので自動で再 shape される。
#[derive(Clone, Copy)]
pub(super) struct TerminalColors {
    pub(super) foreground: gpui::Rgba,
    pub(super) background: gpui::Rgba,
}

/// 表示範囲の行を直接 paint する Element。
///
/// 行は `TerminalFeature` から借用したまま扱い、セルごとの Element を組み立てない。
pub(super) struct TerminalElement {
    pub(super) feature: Entity<TerminalFeature>,
    pub(super) metrics: TerminalMetrics,
    pub(super) range: Range<usize>,
    pub(super) colors: TerminalColors,
}

struct TerminalLine {
    layout: Rc<TerminalLineLayout>,
    origin: Point<Pixels>,
    backgrounds: Vec<PaintQuad>,
}

/// 行の描画方法。セル境界と glyph 位置が揃う行は 1 本の shaped line で描く。
enum TerminalLineLayout {
    Whole(Box<ShapedLine>),
    Cells(Vec<CellLine>),
}

struct CellLine {
    shaped: ShapedLine,
    column: u32,
}

impl TerminalLineLayout {
    fn shaped_line_count(&self) -> usize {
        match self {
            Self::Whole(_) => 1,
            Self::Cells(cells) => cells.len(),
        }
    }
}

pub(crate) struct TerminalPrepaint {
    lines: Vec<TerminalLine>,
}

impl gpui::IntoElement for TerminalElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = TerminalPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height =
            px(self.metrics.row_height.to_f64() as f32 * self.range.len() as f32).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let metrics = self.metrics.clone();
        let range = self.range.clone();
        let colors = self.colors;
        let left = bounds.left();
        let top = bounds.top();
        let mut lines = Vec::with_capacity(range.len());

        // render 中の clone を避けるため、表示行は entity から直接読む。
        // shaped line のキャッシュだけを書き換える。
        self.feature.update(cx, |feature, _| {
            let active = feature.active_id();
            let screen = active.as_ref().and_then(|id| {
                feature
                    .terminals
                    .iter()
                    .find(|terminal| &terminal.id == id)
                    .map(|terminal| &terminal.screen)
            });
            let Some(screen) = screen else {
                return;
            };
            let scrollback_len = screen.scrollback.len();
            let cache = &mut feature.line_cache;
            for (offset, absolute) in range.clone().enumerate() {
                let row = if absolute < scrollback_len {
                    screen.scrollback.get(absolute)
                } else {
                    screen.rows.get(absolute - scrollback_len)
                };
                let Some(row) = row else {
                    continue;
                };
                let key = line_key(row, &metrics, colors);
                let layout = cache.layout(window, &metrics, key);
                let origin = point(
                    left,
                    top + px(offset as f32 * metrics.row_height.to_f64() as f32),
                );
                let backgrounds = background_quads(row, origin, &metrics, colors);
                lines.push(TerminalLine {
                    layout,
                    origin,
                    backgrounds,
                });
            }
        });

        TerminalPrepaint { lines }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let row_height = self.metrics.row_height;
        let cell_width = f32::from(self.metrics.cell_width);
        for line in &mut prepaint.lines {
            for background in line.backgrounds.drain(..) {
                window.paint_quad(background);
            }
            match &*line.layout {
                TerminalLineLayout::Whole(shaped) => {
                    client_ui_kit::gpui_compat::paint_line(
                        shaped,
                        line.origin,
                        row_height,
                        window,
                        cx,
                    );
                }
                TerminalLineLayout::Cells(cells) => {
                    for cell in cells {
                        let origin = point(
                            line.origin.x + px(cell.column as f32 * cell_width),
                            line.origin.y,
                        );
                        client_ui_kit::gpui_compat::paint_line(
                            &cell.shaped,
                            origin,
                            row_height,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }
}

/// 行内容のキャッシュ。セル境界と glyph 位置が揃う行だけ 1 本の shaped line にする。
#[derive(Default)]
pub(super) struct TerminalLineCache {
    layouts: HashMap<TerminalLineKey, Rc<TerminalLineLayout>>,
    shaped_lines: usize,
}

impl TerminalLineCache {
    /// フォント設定の変更など、キーに含めていない条件が変わったときに捨てる。
    pub(super) fn clear(&mut self) {
        self.layouts.clear();
        self.shaped_lines = 0;
    }

    fn layout(
        &mut self,
        window: &Window,
        metrics: &TerminalMetrics,
        key: TerminalLineKey,
    ) -> Rc<TerminalLineLayout> {
        if let Some(layout) = self.layouts.get(&key) {
            return layout.clone();
        }
        let layout = Rc::new(build_layout(window, metrics, &key));
        let added = layout.shaped_line_count();
        if self.shaped_lines + added > MAX_CACHED_SHAPED_LINES {
            self.clear();
        }
        self.shaped_lines += added;
        self.layouts.insert(key, layout.clone());
        layout
    }
}

#[derive(PartialEq, Eq, Hash)]
struct TerminalLineKey {
    font_family: SharedString,
    font_size_bits: u32,
    /// セル境界の計算に使う幅。変わると配置も変わるのでキーに含める。
    cell_width_bits: u32,
    text: String,
    cells: Vec<TerminalCellKey>,
}

impl TerminalLineKey {
    /// 隣接する同じスタイルのセルを 1 つの run にまとめる。
    fn runs(&self) -> Vec<TerminalRun> {
        let mut runs: Vec<TerminalRun> = Vec::new();
        for cell in &self.cells {
            let run = cell.run();
            match runs.last_mut() {
                Some(last) if last.same_style(&run) => last.len += run.len,
                _ => runs.push(run),
            }
        }
        runs
    }
}

/// セル 1 つ分の表示情報。文字列は `TerminalLineKey::text` の byte 範囲で参照する。
#[derive(PartialEq, Eq, Hash)]
struct TerminalCellKey {
    byte_len: usize,
    width: u8,
    color: u32,
    bold: bool,
    italic: bool,
    underline: bool,
}

impl TerminalCellKey {
    fn run(&self) -> TerminalRun {
        TerminalRun {
            len: self.byte_len,
            color: self.color,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TerminalRun {
    len: usize,
    color: u32,
    bold: bool,
    italic: bool,
    underline: bool,
}

impl TerminalRun {
    fn same_style(&self, other: &Self) -> bool {
        self.color == other.color
            && self.bold == other.bold
            && self.italic == other.italic
            && self.underline == other.underline
    }

    fn to_text_run(self, metrics: &TerminalMetrics) -> TextRun {
        let mut font = gpui::font(metrics.font_family.clone());
        if self.bold {
            font.weight = gpui::FontWeight::BOLD;
        }
        if self.italic {
            font.style = gpui::FontStyle::Italic;
        }
        let color = Hsla::from(gpui::rgba(self.color));
        TextRun {
            len: self.len,
            font,
            color,
            background_color: None,
            underline: self.underline.then_some(UnderlineStyle {
                thickness: UNDERLINE_THICKNESS,
                color: Some(color),
                wavy: false,
            }),
            strikethrough: None,
        }
    }
}

/// 行全体を shape し、セル境界と一致するなら 1 本の line で描く。
/// 一致しない行（ワイド文字やフォールバック glyph など）はセル単位に分けて
/// セル幅の位置へ描き、背景 quad やカーソルとずれないようにする。
fn build_layout(
    window: &Window,
    metrics: &TerminalMetrics,
    key: &TerminalLineKey,
) -> TerminalLineLayout {
    let runs = key
        .runs()
        .iter()
        .map(|run| run.to_text_run(metrics))
        .collect::<Vec<_>>();
    let shaped = window.text_system().shape_line(
        SharedString::from(key.text.clone()),
        metrics.font_size,
        &runs,
        None,
    );
    if boundaries_aligned(&shaped, &key.cells, metrics.cell_width) {
        return TerminalLineLayout::Whole(Box::new(shaped));
    }

    let mut cells = Vec::new();
    let mut column = 0u32;
    let mut byte = 0usize;
    for cell in &key.cells {
        let text = &key.text[byte..byte + cell.byte_len];
        // 空白だけのセルは描く文字がない。下線は見えるので残す。
        if text != " " || cell.underline {
            let run = cell.run().to_text_run(metrics);
            let shaped = window.text_system().shape_line(
                SharedString::from(text.to_owned()),
                metrics.font_size,
                &[run],
                None,
            );
            cells.push(CellLine { shaped, column });
        }
        byte += cell.byte_len;
        column += u32::from(cell.width);
    }
    TerminalLineLayout::Cells(cells)
}

/// 各行のセル開始位置・終端が、glyph の advance と一致するか確認する。
fn boundaries_aligned(shaped: &ShapedLine, cells: &[TerminalCellKey], cell_width: Pixels) -> bool {
    let cell_width = f32::from(cell_width);
    let mut byte = 0usize;
    let mut column = 0u32;
    for cell in cells {
        let expected = column as f32 * cell_width;
        let actual = f32::from(shaped.x_for_index(byte));
        if (actual - expected).abs() > CELL_ALIGNMENT_TOLERANCE {
            return false;
        }
        byte += cell.byte_len;
        column += u32::from(cell.width);
    }
    let expected = column as f32 * cell_width;
    let actual = f32::from(shaped.x_for_index(byte));
    (actual - expected).abs() <= CELL_ALIGNMENT_TOLERANCE
}

/// 行の表示内容をキーにする。空白セルも含めて従来と同じ文字列・スタイルを作る。
fn line_key(
    row: &TerminalRow,
    metrics: &TerminalMetrics,
    colors: TerminalColors,
) -> TerminalLineKey {
    let mut text = String::new();
    let mut cells = Vec::with_capacity(row.cells.len());
    for cell in &row.cells {
        // ワイド文字の spacer (width 0) は前のセルが文字を持つ。
        if cell.width == 0 {
            continue;
        }
        let piece = if cell.text.is_empty() {
            " "
        } else {
            cell.text.as_str()
        };
        text.push_str(piece);
        cells.push(TerminalCellKey {
            byte_len: piece.len(),
            width: cell.width,
            color: u32::from(foreground(cell, colors)),
            bold: cell.bold,
            italic: cell.italic,
            underline: cell.underline,
        });
    }
    TerminalLineKey {
        font_family: metrics.font_family.clone(),
        font_size_bits: f32::from(metrics.font_size).to_bits(),
        cell_width_bits: f32::from(metrics.cell_width).to_bits(),
        text,
        cells,
    }
}

/// セルの背景を、同じ色が続く範囲ごとの quad にする。
fn background_quads(
    row: &TerminalRow,
    origin: Point<Pixels>,
    metrics: &TerminalMetrics,
    colors: TerminalColors,
) -> Vec<PaintQuad> {
    let mut quads = Vec::new();
    let mut column = 0u32;
    let mut current: Option<(u32, u32, gpui::Rgba)> = None;

    for cell in &row.cells {
        let next = background(cell, colors);
        match (current, next) {
            (Some((start, width, color)), Some(next)) if color == next => {
                current = Some((start, width + u32::from(cell.width), color));
            }
            (current_run, next) => {
                if let Some((start, width, color)) = current_run {
                    quads.push(background_quad(origin, start, width, metrics, color));
                }
                current = next.map(|color| (column, u32::from(cell.width), color));
            }
        }
        column += u32::from(cell.width);
    }
    if let Some((start, width, color)) = current {
        quads.push(background_quad(origin, start, width, metrics, color));
    }
    quads
}

fn background_quad(
    origin: Point<Pixels>,
    start: u32,
    width: u32,
    metrics: &TerminalMetrics,
    color: gpui::Rgba,
) -> PaintQuad {
    let cell_width = metrics.cell_width.to_f64() as f32;
    fill(
        Bounds::new(
            point(origin.x + px(start as f32 * cell_width), origin.y),
            size(px(width as f32 * cell_width), metrics.row_height),
        ),
        color,
    )
}
