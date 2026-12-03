use super::*;

fn metrics() -> TerminalMetrics {
    TerminalMetrics {
        cell_width: px(8.0),
        row_height: px(16.0),
        font_family: "test-mono".into(),
        font_size: px(13.0),
    }
}

fn colors() -> TerminalColors {
    TerminalColors {
        foreground: rgba(200, 200, 200),
        background: rgba(10, 10, 10),
    }
}

struct NoopView;

impl gpui::Render for NoopView {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

#[gpui::test]
fn glyph_advance_mismatch_falls_back_to_cell_layout(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;

    let window = cx.add_window(|_, _| NoopView);
    cx.update_window(window.into(), |_, window, _| {
        let mut row = TerminalRow::empty(2);
        row.cells[0].text = "a".to_owned();
        row.cells[1].text = "a".to_owned();
        let mut metrics = metrics();
        let runs = line_key(&row, &metrics, colors()).runs();
        let run = runs[0].to_text_run(&metrics);
        let shaped =
            window
                .text_system()
                .shape_line("aa".into(), metrics.font_size, &[run], None);
        metrics.cell_width = shaped.x_for_index(1);

        let aligned = build_layout(window, &metrics, &line_key(&row, &metrics, colors()));
        assert!(matches!(aligned, TerminalLineLayout::Whole(_)));

        // glyph の advance がセル幅と一致しない場合はセル単位の配置にする。
        metrics.cell_width = px(f32::from(metrics.cell_width) / 3.0);
        let fallback = build_layout(window, &metrics, &line_key(&row, &metrics, colors()));
        assert!(matches!(fallback, TerminalLineLayout::Cells(_)));
    })
    .unwrap();
}

#[test]
fn wide_character_spacers_are_skipped_and_equal_styles_merge() {
    let mut row = TerminalRow::empty(4);
    row.cells[0].text = "あ".to_owned();
    row.cells[0].width = 2;
    row.cells[1].text = String::new();
    row.cells[1].width = 0;
    row.cells[2].text = "x".to_owned();
    row.cells[3].text = "y".to_owned();
    row.cells[3].bold = true;

    let key = line_key(&row, &metrics(), colors());
    assert_eq!(key.text, "あxy");
    assert_eq!(key.cells.len(), 3);
    assert_eq!(key.cells[0].width, 2);
    let runs = key.runs();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].len, 4);
    assert!(runs[0].same_style(&TerminalRun {
        len: 0,
        color: u32::from(colors().foreground),
        bold: false,
        italic: false,
        underline: false,
    }));
    assert_eq!(runs[1].len, 1);
    assert!(runs[1].bold);
}

#[test]
fn line_key_includes_cell_widths_and_metrics() {
    let mut row = TerminalRow::empty(2);
    row.cells[0].text = "a".to_owned();
    let narrow = line_key(&row, &metrics(), colors());

    row.cells[0].width = 2;
    let wide = line_key(&row, &metrics(), colors());
    assert!(narrow != wide);

    let mut other_metrics = metrics();
    other_metrics.cell_width = px(9.0);
    assert!(narrow != line_key(&row, &other_metrics, colors()));
}

#[test]
fn line_key_is_stable_until_the_row_content_changes() {
    let mut row = TerminalRow::empty(3);
    row.cells[0].text = "a".to_owned();
    row.cells[1].text = "b".to_owned();
    let first = line_key(&row, &metrics(), colors());
    let same = line_key(&row.clone(), &metrics(), colors());
    assert!(first == same);

    row.cells[1].text = "c".to_owned();
    let changed = line_key(&row, &metrics(), colors());
    assert!(first != changed);
}

#[test]
fn background_quads_merge_adjacent_cells_and_paint_inverse_cells() {
    let mut row = TerminalRow::empty(4);
    row.cells[0].background = TerminalColor::Indexed(1);
    row.cells[1].background = TerminalColor::Indexed(1);
    row.cells[3].inverse = true;

    let quads = background_quads(&row, point(px(0.0), px(0.0)), &metrics(), colors());
    // 既定背景 (cell 2) は透明。cell 3 の反転は既定前景で塗る。
    assert_eq!(quads.len(), 2);
    assert_eq!(quads[0].bounds.origin, point(px(0.0), px(0.0)));
    assert_eq!(quads[0].bounds.size.width, px(16.0));
    assert_eq!(quads[1].bounds.origin.x, px(24.0));
    assert_eq!(quads[1].bounds.size.width, px(8.0));
}
