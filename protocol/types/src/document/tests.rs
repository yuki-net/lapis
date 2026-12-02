use std::path::PathBuf;

use super::Document;
use super::codec::encode_text;
use super::model::{Encoding, ExternalChange, FileData, FileFingerprint, Revision};

fn fingerprint(bytes: &[u8]) -> FileFingerprint {
    FileFingerprint::new(bytes.len() as u64, Some(1), 42)
}

#[test]
fn revision_changes_for_edit_undo_and_redo() {
    let mut document = Document::new();
    document.replace_char_range(0..0, "# Snowfairy").unwrap();
    assert_eq!(document.revision().number(), 1);
    assert!(document.undo());
    assert_eq!(document.revision().number(), 2);
    assert!(document.redo());
    assert_eq!(document.revision().number(), 3);
    assert_eq!(document.content_for_save(), "# Snowfairy");
}

#[test]
fn discard_preserves_encoding_or_resets_unsaved_state_and_never_undoes_discarded_edits() {
    let bytes = encode_text("saved😀", Encoding::Utf16Le);
    let saved = FileData {
        fingerprint: fingerprint(&bytes),
        bytes,
    };
    let mut document = Document::from_file(PathBuf::from("note.md"), saved.clone()).unwrap();
    document.replace_char_range(0..6, "dirty").unwrap();
    let dirty = document.clone();
    assert!(document.discard(None).is_err());
    assert_eq!(document, dirty);
    document.discard(Some(saved)).unwrap();
    assert_eq!(document.content_for_save(), "saved😀");
    assert_eq!(document.encoding(), Encoding::Utf16Le);
    assert!(document.revision() > dirty.revision());
    assert!(!document.is_dirty());
    assert!(!document.undo());
    assert!(!document.redo());
    let mut draft = Document::draft(
        PathBuf::from("new.md"),
        "never saved".to_owned(),
        Encoding::Utf8Bom,
    );
    let revision = draft.revision();
    draft.discard(None).unwrap();
    assert!(draft.path().is_none());
    assert!(draft.is_empty());
    assert!(!draft.is_dirty());
    assert!(draft.revision() > revision);
}

#[test]
fn utf16_round_trip_preserves_bom_and_unicode() {
    let original = encode_text("日本😀\r\n", Encoding::Utf16Le);
    let document = Document::from_file(
        PathBuf::from("note.txt"),
        FileData {
            fingerprint: fingerprint(&original),
            bytes: original.clone(),
        },
    )
    .unwrap();
    assert_eq!(document.encoding(), Encoding::Utf16Le);
    assert_eq!(document.encoded_bytes(), original);
}

#[test]
fn external_changes_are_not_silently_ignored() {
    let bytes = b"hello";
    let document = Document::from_file(
        PathBuf::from("note.md"),
        FileData {
            fingerprint: fingerprint(bytes),
            bytes: bytes.to_vec(),
        },
    )
    .unwrap();
    let changed = FileFingerprint::new(6, Some(2), 99);
    assert_eq!(
        document.external_change(Some(&changed)),
        ExternalChange::Modified
    );
    assert_eq!(document.external_change(None), ExternalChange::Deleted);
}

#[test]
fn draft_keeps_requested_encoding_and_starts_dirty() {
    let document = Document::draft(
        PathBuf::from("new.ts"),
        "const value = 1;".to_owned(),
        Encoding::Utf8Bom,
    );

    assert!(document.is_dirty());
    assert_eq!(document.revision().number(), 1);
    assert_eq!(document.encoding(), Encoding::Utf8Bom);
    assert!(document.encoded_bytes().starts_with(&[0xef, 0xbb, 0xbf]));
}

#[test]
fn dirty_does_not_depend_on_max_revision() {
    // 番兵値方式では revision が飽和すると dirty を失っていた。
    let mut document = Document::from_snapshot(
        Some(PathBuf::from("note.md")),
        "saved".to_owned(),
        Encoding::Utf8,
        Revision::new(u64::MAX),
        true,
    );
    assert!(document.is_dirty());
    document
        .replace_char_range(0..5, "changed")
        .expect("edit should apply");
    assert_eq!(document.revision().number(), u64::MAX);
    assert!(document.is_dirty());
    document.mark_saved(PathBuf::from("note.md"), fingerprint(b"changed"));
    assert!(!document.is_dirty());
}

#[test]
fn clean_snapshot_is_not_dirty_even_at_max_revision() {
    let document = Document::from_snapshot(
        Some(PathBuf::from("note.md")),
        "saved".to_owned(),
        Encoding::Utf8,
        Revision::new(u64::MAX),
        false,
    );
    assert!(!document.is_dirty());
}
