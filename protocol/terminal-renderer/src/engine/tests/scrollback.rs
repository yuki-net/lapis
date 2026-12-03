use super::*;

#[test]
fn scrollback_delta_detects_drop_plus_append() {
    use super::compute_scrollback_delta;

    // drop + append ケース: old = [A, B, C, D], new = [C, D, E, F]
    // → dropped = 2, rows = [E, F]
    let row_a = TerminalRow::from_text(40, "A");
    let row_b = TerminalRow::from_text(40, "B");
    let row_c = TerminalRow::from_text(40, "C");
    let row_d = TerminalRow::from_text(40, "D");
    let row_e = TerminalRow::from_text(40, "E");
    let row_f = TerminalRow::from_text(40, "F");

    let old = vec![row_a, row_b, row_c.clone(), row_d.clone()];
    let new = vec![row_c.clone(), row_d.clone(), row_e.clone(), row_f.clone()];

    let delta = compute_scrollback_delta(&old, &new).expect("should detect drop+append");

    assert!(!delta.reset, "drop+append should not fall back to reset");
    assert_eq!(delta.dropped, 2, "should drop 2 rows (A, B)");
    assert_eq!(delta.rows.len(), 2, "should append 2 rows (E, F)");
    // delta.rowsはnewのoverlap以降なので[E, F]
    assert!(delta.rows[0].plain_text().starts_with("E"));
    assert!(delta.rows[1].plain_text().starts_with("F"));
}

#[test]
fn scrollback_delta_at_max_length() {
    use super::compute_scrollback_delta;

    // MAX_SCROLLBACK_LINES到達後、scrollbackが2000→2000でもdeltaが生成されることを確認
    let mut old = Vec::with_capacity(100);
    for i in 0..100 {
        old.push(TerminalRow::from_text(40, &format!("line{}", i)));
    }

    // 古い2行がdropされて新しい2行がappendされる
    let mut new = Vec::with_capacity(100);
    for i in 2..102 {
        new.push(TerminalRow::from_text(40, &format!("line{}", i)));
    }

    let delta = compute_scrollback_delta(&old, &new).expect("should detect delta at max length");

    assert!(!delta.reset, "should not reset at max length");
    assert_eq!(delta.dropped, 2, "should drop 2 rows");
    assert_eq!(delta.rows.len(), 2, "should append 2 rows");
}

#[test]
fn scrollback_delta_pure_append() {
    use super::compute_scrollback_delta;

    // 純粋なappend: old = [A, B], new = [A, B, C]
    let row_a = TerminalRow::from_text(40, "A");
    let row_b = TerminalRow::from_text(40, "B");
    let row_c = TerminalRow::from_text(40, "C");

    let old = vec![row_a.clone(), row_b.clone()];
    let new = vec![row_a, row_b, row_c.clone()];

    let delta = compute_scrollback_delta(&old, &new).expect("should detect append");

    assert!(!delta.reset);
    assert_eq!(delta.dropped, 0, "should not drop any rows");
    assert_eq!(delta.rows.len(), 1, "should append 1 row");
    assert!(delta.rows[0].plain_text().starts_with("C"));
}

#[test]
fn scrollback_delta_pure_front_drop() {
    use super::compute_scrollback_delta;

    // 純粋な先頭drop: old = [A, B, C], new = [B, C]
    // dropped=1はscrollback先頭から1行削除することを意味する
    let row_a = TerminalRow::from_text(40, "A");
    let row_b = TerminalRow::from_text(40, "B");
    let row_c = TerminalRow::from_text(40, "C");

    let old = vec![row_a, row_b.clone(), row_c.clone()];
    let new = vec![row_b, row_c];

    let delta = compute_scrollback_delta(&old, &new).expect("should detect front drop");

    assert!(!delta.reset, "front drop should not reset");
    assert_eq!(delta.dropped, 1, "should drop 1 row from front");
    assert!(delta.rows.is_empty(), "should not append any rows");
}

#[test]
fn scrollback_delta_tail_truncate_resets() {
    use super::compute_scrollback_delta;

    // 末尾truncate: old = [A, B, C], new = [A, B]
    // これは先頭dropではなく末尾削除なので、incremental表現できない→reset
    let row_a = TerminalRow::from_text(40, "A");
    let row_b = TerminalRow::from_text(40, "B");
    let row_c = TerminalRow::from_text(40, "C");

    let old = vec![row_a.clone(), row_b.clone(), row_c];
    let new = vec![row_a, row_b];

    let delta = compute_scrollback_delta(&old, &new).expect("should detect tail truncate");

    // 末尾truncateはincrementalに表現できないためreset
    assert!(delta.reset, "tail truncate should reset");
    assert_eq!(delta.dropped, 0, "reset should have dropped=0");
    assert_eq!(delta.rows.len(), 2, "reset should contain all new rows");
}
#[test]
fn scrollback_delta_same_length_replacement() {
    // lengthが同じでも内容が変わっているケース
    use super::compute_scrollback_delta;

    let row_a = TerminalRow::empty(40);
    let row_b = TerminalRow::empty(40);
    // 内容が異なることを確認（デフォルトは空なので同じ）
    // このテストはcompute_scrollback_deltaの動作を確認

    let old = vec![row_a.clone()];
    let new = vec![row_b.clone()];

    // 内容が同じなのでNone
    let delta = compute_scrollback_delta(&old, &new);
    assert!(delta.is_none(), "same content should return None");
}

#[test]
fn scrollback_grows_and_delta_appends() {
    // scrollbackが増加する際にdeltaが正しくappendされる
    let (mut engine, _writes) = engine();

    // 初回出力
    engine.process(b"first\n");
    let delta1 = engine.process(b"second\n");

    // deltaが生成されることを確認
    assert!(delta1.revision > 0);

    // 大量出力でscrollbackを作成
    for i in 0..50 {
        engine.process(format!("output{}\n", i).as_bytes());
    }

    let screen = engine.screen();
    assert!(
        !screen.scrollback.is_empty(),
        "should have scrollback after many outputs"
    );
}

fn assert_scrollback_roundtrip(
    old: &[&str],
    new: &[&str],
) -> protocol_types::terminal::TerminalScrollbackDelta {
    let size = TerminalSize::new(40, 4);
    let rows = |texts: &[&str]| {
        texts
            .iter()
            .map(|text| TerminalRow::from_text(40, text))
            .collect()
    };
    let mut client = TerminalScreen::empty(size);
    client.scrollback = rows(old);
    let mut expected = client.clone();
    expected.scrollback = rows(new);
    let scrollback = compute_scrollback_delta(&client.scrollback, &expected.scrollback)
        .expect("scrollback must change");
    client
        .apply_delta(&TerminalDelta {
            revision: 1,
            size,
            changed_rows: Vec::new(),
            cursor: client.cursor,
            modes: client.modes,
            scrollback: Some(scrollback.clone()),
        })
        .unwrap();
    assert_eq!(client, expected, "{old:?} -> {new:?}");
    scrollback
}

#[test]
fn delta_apply_restores_scrollback_append() {
    assert!(!assert_scrollback_roundtrip(&["A"], &["A", "B", "C"]).reset);
    assert!(!assert_scrollback_roundtrip(&["A", "B"], &["A", "B", "C"]).reset);
}

#[test]
fn delta_apply_restores_scrollback_common_prefix_replacement() {
    for (old, new) in [
        (vec!["A", "B"], vec!["A", "C"]),
        (vec!["A", "B", "C"], vec!["A", "X", "C"]),
        (vec!["A", "A", "B"], vec!["A", "B", "C"]),
        (vec!["A", "B", "C"], vec!["A", "X", "Y"]),
    ] {
        assert!(assert_scrollback_roundtrip(&old, &new).reset);
    }
}

#[test]
fn delta_apply_restores_scrollback_front_drop() {
    let delta = assert_scrollback_roundtrip(&["A", "B", "C"], &["B", "C"]);
    assert!(!delta.reset);
    assert_eq!(delta.dropped, 1);
}

#[test]
fn delta_apply_restores_scrollback_drop_plus_append() {
    let delta = assert_scrollback_roundtrip(&["A", "B", "C", "D"], &["C", "D", "E", "F"]);
    assert!(!delta.reset);
    assert_eq!(delta.dropped, 2);
    assert_eq!(delta.rows.len(), 2);
}

#[test]
fn delta_apply_restores_scrollback_bounded_shift() {
    let delta = assert_scrollback_roundtrip(&["A", "B", "C"], &["B", "C", "D"]);
    assert!(!delta.reset);
    assert_eq!(delta.dropped, 1);
}

#[test]
fn delta_apply_restores_scrollback_tail_truncate() {
    assert!(assert_scrollback_roundtrip(&["A", "B", "C"], &["A", "B"]).reset);
}
