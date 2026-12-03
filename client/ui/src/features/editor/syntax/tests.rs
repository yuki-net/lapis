use super::*;
use protocol_types::document::{Encoding, Revision};

fn doc(path: &str, text: &str) -> Document {
    Document::from_snapshot(
        Some(path.into()),
        text.into(),
        Encoding::Utf8,
        Revision::new(1),
        false,
    )
}

fn assert_coverage(lines: &Lines, document: &Document) {
    assert_eq!(lines.len(), document.len_lines());
    for (i, spans) in lines.iter().enumerate() {
        let raw = document.line(i).unwrap();
        let mut end = 0;
        for span in spans.iter() {
            assert_eq!(span.range.start, end);
            assert!(raw.get(span.range.clone()).is_some());
            end = span.range.end;
        }
        assert_eq!(end, raw.len());
    }
}

#[test]
fn typing_preserves_colors_and_unaffected_line_storage_until_parse_finishes() {
    let latest = AtomicU64::new(1);
    let text = "// header\nlet s = \"日本\";\nfn a() {}\nfn b() {}\nfn c() {}\n";
    let mut document = doc("a.rs", text);
    let mut cache = SyntaxCache::default();
    let mut lines = cache.update(&document, 1, &latest).unwrap();
    let tail = lines[4].clone();
    let cursor = document
        .byte_to_char(text.find("日本").unwrap() + "日".len())
        .unwrap();
    let original_spans = lines[1].len();
    let original_scopes = lines[1]
        .iter()
        .find(|s| {
            s.range
                .contains(&document.line(1).unwrap().find("日本").unwrap())
        })
        .unwrap()
        .scopes
        .clone();
    for n in 0..100 {
        let before = document.clone();
        document
            .replace_char_range(cursor + n..cursor + n, "😀")
            .unwrap();
        rebase(&mut lines, &before, &document, cursor + n..cursor + n).unwrap();
        assert_coverage(&lines, &document);
        assert!(lines[1].len() <= original_spans + 2);
        assert!(Arc::ptr_eq(&tail, &lines[4]));
        let raw = document.line(1).unwrap();
        let emoji = raw.find('😀').unwrap();
        assert_eq!(
            lines[1]
                .iter()
                .find(|s| s.range.contains(&emoji))
                .unwrap()
                .scopes,
            original_scopes
        );
    }
    assert_eq!(cache.parsed, document.len_lines()); // 表示範囲の補正ではparserを呼ばない。
    assert_eq!(
        cache.update(&document, 1, &latest),
        SyntaxCache::default().update(&document, 1, &latest)
    );
}

#[test]
fn provisional_ranges_cover_multiline_replacements_and_crlf_boundary_changes() {
    let latest = AtomicU64::new(1);
    let mut document = doc("a.rs", "fn main() {\r\n let x = \"日😀\";\r\n}\n");
    let mut lines = SyntaxCache::default()
        .update(&document, 1, &latest)
        .unwrap();
    for (range, replacement) in [
        (15..18, "日本\r\n😀\n"),
        (2..22, "x"),
        (0..0, "\r"),
        (1..1, "\n"),
        (0..1, ""),
        (0..0, "\r"),
    ] {
        let before = document.clone();
        document
            .replace_char_range(range.clone(), replacement)
            .unwrap();
        rebase(&mut lines, &before, &document, range).unwrap();
        assert_coverage(&lines, &document);
    }
    let before = document.clone();
    document
        .replace_char_range(0..document.len_chars(), "")
        .unwrap();
    rebase(&mut lines, &before, &document, 0..before.len_chars()).unwrap();
    assert_coverage(&lines, &document);
}

#[test]
fn provisional_ranges_stay_valid_during_successive_unicode_edits() {
    let latest = AtomicU64::new(1);
    let mut document = doc("a.rs", "let s = \"日😀\";\r\n/* comment */\n");
    let mut lines = SyntaxCache::default()
        .update(&document, 1, &latest)
        .unwrap();
    let replacements = ["x", "😀", "\r", "\n", "", "日本", "/*", "\""];
    let mut seed = 7u64;
    for _ in 0..500 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let start = seed as usize % (document.len_chars() + 1);
        let end = (start + (seed >> 32) as usize % 4).min(document.len_chars());
        let replacement = replacements[(seed >> 16) as usize % replacements.len()];
        let before = document.clone();
        document
            .replace_char_range(start..end, replacement)
            .unwrap();
        rebase(&mut lines, &before, &document, start..end).unwrap();
        assert_coverage(&lines, &document);
    }
}

#[test]
fn bundled_detection_and_scope_byte_boundaries() {
    let latest = AtomicU64::new(1);
    for (path, name) in [
        ("a.rs", "Rust"),
        ("a.html", "HTML"),
        ("a.css", "CSS"),
        ("a.js", "JavaScript"),
        ("a.json", "JSON"),
        ("a.md", "Markdown"),
        ("Makefile", "Makefile"),
    ] {
        assert_eq!(detect(Some(Path::new(path)), "").name, name);
    }
    // バンドルにない言語の対応をLanguageRegistryから推測しない。
    assert_eq!(
        detect(Some(Path::new("a.unknown-snowfairy")), "").name,
        "Plain Text"
    );
    for syntax in SYNTAXES.syntaxes() {
        for extension in &syntax.file_extensions {
            assert!(SYNTAXES.find_syntax_by_extension(extension).is_some());
        }
    }
    let document = doc(
        "a.rs",
        "/* 日本語😀\r\n comment */\nfn main() { let s = \"😀\"; }\n",
    );
    let mut cache = SyntaxCache::default();
    let lines = cache.update(&document, 1, &latest).unwrap();
    assert!(lines[1].iter().any(|s| {
        s.scopes
            .iter()
            .any(|s| s.to_string().starts_with("comment"))
    }));
    for (i, spans) in lines.iter().enumerate() {
        let raw = document.line(i).unwrap();
        assert_eq!(
            spans.iter().map(|s| s.range.len()).sum::<usize>(),
            raw.len()
        );
        for span in spans.iter() {
            assert!(raw.get(span.range.clone()).is_some());
        }
    }
    println!(
        "bundled syntaxes: {}, TypeScript: {}",
        SYNTAXES.syntaxes().len(),
        detect(Some(Path::new("a.ts")), "").name
    );
}

#[test]
fn incremental_matches_fresh_after_multiline_edits_and_undo() {
    let latest = AtomicU64::new(1);
    let mut document = doc("a.rs", &"fn main() {}\n".repeat(200));
    let mut cache = SyntaxCache::default();
    cache.update(&document, 1, &latest).unwrap();
    document
        .replace_char_range(0..0, "/*\n日本😀\n*/\n")
        .unwrap();
    let incremental = cache.update(&document, 1, &latest).unwrap();
    assert!(cache.parsed < 10);
    assert_eq!(
        incremental,
        SyntaxCache::default()
            .update(&document, 1, &latest)
            .unwrap()
    );
    document.replace_char_range(0..2, "").unwrap();
    assert_eq!(
        cache.update(&document, 1, &latest),
        SyntaxCache::default().update(&document, 1, &latest)
    );
    latest.store(2, Ordering::Relaxed);
    assert!(cache.update(&document, 1, &latest).is_none());
    assert!(cache.update(&document, 2, &latest).is_some());
}

#[test]
fn embedded_html_and_fallback() {
    let latest = AtomicU64::new(1);
    let document = doc(
        "a.html",
        "<style>body { color: red; }</style>\n<script>const s = '日本😀';</script>\n",
    );
    let mut cache = SyntaxCache::default();
    let result = cache.update(&document, 1, &latest).unwrap();
    assert!(result[0].iter().any(|s| {
        s.scopes
            .iter()
            .any(|s| s.to_string().contains("source.css"))
    }));
    assert!(
        result[1]
            .iter()
            .any(|s| s.scopes.iter().any(|s| s.to_string().contains("source.js")))
    );
    assert!(
        cache
            .update(&doc("a.rs", &"x".repeat(MAX_LINE_BYTES + 1)), 1, &latest)
            .is_none()
    );
}

#[test]
#[ignore = "手動性能測定"]
fn measure_editor_syntax() {
    use crate::time::Instant;
    let start = Instant::now();
    LazyLock::force(&SYNTAXES);
    println!(
        "syntax_set_init={:?}, syntaxes={}",
        start.elapsed(),
        SYNTAXES.syntaxes().len()
    );
    let latest = AtomicU64::new(1);
    for count in [1_000, 10_000, 40_000] {
        let mut document = doc(
            "a.rs",
            &"fn main() { let s = \"日本😀\"; }\r\n".repeat(count),
        );
        let mut cache = SyntaxCache::default();
        let start = Instant::now();
        cache.update(&document, 1, &latest).unwrap();
        let initial = start.elapsed();
        document.replace_char_range(3..7, "test").unwrap();
        let start = Instant::now();
        cache.update(&document, 1, &latest).unwrap();
        println!(
            "lines={count} initial_parse={initial:?} edit_parse={:?} parsed_lines={}",
            start.elapsed(),
            cache.parsed
        );
    }
}
