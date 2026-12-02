use super::*;

#[test]
#[ignore = "wezterm-term 既知制限（下のコメント参照）により現在は失敗する。wezterm の revision 更新時に再確認する"]
fn engine_keeps_split_utf8_and_combining_cells_in_the_model() {
    // wezterm-termの既知制限:
    // base characterとcombining markが別advance_bytes chunkに分割された場合、
    // combining markが失われる。P0では許容し、Snowfairy独自補正は行わない。
    // https://github.com/wezterm/wezterm/issues/
    // 将来revision更新時に修正確認できる状態にする。
    let (mut engine, _replies) = engine();
    let text = "你e".as_bytes();
    engine.process(&text[..1]);
    engine.process(&text[1..]);
    engine.process("\u{301}".as_bytes());
    let screen = engine.screen();

    assert_eq!(screen.rows[0].cells[0].text, "你");
    assert_eq!(screen.rows[0].cells[0].width, 2);
    assert_eq!(screen.rows[0].cells[1].width, 0);
    assert_eq!(screen.rows[0].cells[2].text, "e\u{301}");
}

#[test]
fn engine_exports_attributes_colors_modes_and_cursor() {
    let (mut engine, _replies) = engine();
    engine.process(b"\x1b[1;3;4;31;44mA\x1b[2;5H");
    let screen = engine.screen();

    let cell = &screen.rows[0].cells[0];
    assert_eq!(cell.foreground, TerminalColor::Indexed(1));
    assert_eq!(cell.background, TerminalColor::Indexed(4));
    assert!(cell.bold && cell.italic && cell.underline);
    assert_eq!(screen.cursor.row, 1);
    assert_eq!(screen.cursor.column, 4);
    assert!(screen.cursor.visible);
}

#[test]
fn engine_tracks_alternate_screen_and_answers_terminal_queries() {
    let (mut engine, replies) = engine();
    engine.process(b"\x1b[?1049hALT");
    assert!(engine.screen().modes.alternate_screen);

    engine.process(b"\x1b[6n");
    assert_eq!(
        replies.recv_timeout(Duration::from_secs(5)).unwrap(),
        b"\x1b[1;4R"
    );

    engine.process(b"\x1b[?1049l");
    assert!(!engine.screen().modes.alternate_screen);
}
