use std::path::PathBuf;

use super::*;

#[test]
fn terminal_profile_serializes_env_and_args() {
    let profile = TerminalProfile::new("shell", "Shell", "/bin/sh")
        .with_args(["-l", "-i"])
        .with_env([("TERM", "xterm-256color")]);
    let loaded: TerminalProfile =
        serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
    assert_eq!(loaded, profile);
}

#[test]
fn terminal_snapshot_round_trips_the_renderer_model() {
    let mut screen = TerminalScreen::empty(TerminalSize::new(120, 36));
    screen.rows[0].cells[0] = TerminalCell {
        text: "あ".to_owned(),
        width: 2,
        foreground: TerminalColor::Rgb {
            red: 1,
            green: 2,
            blue: 3,
        },
        background: TerminalColor::Indexed(4),
        bold: true,
        italic: false,
        underline: true,
        dim: false,
        inverse: false,
    };
    let snapshot = TerminalSnapshot {
        id: TerminalId::new("terminal-1"),
        cwd: PathBuf::from("workspace"),
        status: TerminalStatus::Running,
        revision: 7,
        screen,
    };
    let encoded = serde_json::to_vec(&snapshot).unwrap();
    let decoded: TerminalSnapshot = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(decoded, snapshot);
    assert_eq!(decoded.screen.rows[0].cells[0].width, 2);
}

#[test]
fn terminal_input_is_semantic_and_lossless_over_json() {
    let input = TerminalInput::Key(TerminalKeyEvent {
        key: TerminalKey::ArrowUp,
        modifiers: TerminalModifiers {
            control: true,
            ..Default::default()
        },
    });
    let encoded = serde_json::to_vec(&input).unwrap();
    assert_eq!(
        serde_json::from_slice::<TerminalInput>(&encoded).unwrap(),
        input
    );
    assert!(!String::from_utf8_lossy(&encoded).contains("\\u001b"));
}

#[test]
fn row_plain_text_skips_wide_character_spacers() {
    let row = TerminalRow {
        cells: vec![
            TerminalCell {
                text: "界".to_owned(),
                width: 2,
                ..Default::default()
            },
            TerminalCell {
                text: String::new(),
                width: 0,
                ..Default::default()
            },
            TerminalCell::default(),
        ],
        wrapped: false,
    };
    assert_eq!(row.plain_text(), "界 ");
}

#[test]
fn terminal_delta_appends_and_truncates_scrollback() {
    let mut screen = TerminalScreen::empty(TerminalSize::new(4, 1));
    screen.scrollback = vec![
        TerminalRow {
            cells: vec![
                TerminalCell {
                    text: "a".to_owned(),
                    ..Default::default()
                };
                4
            ],
            wrapped: false,
        },
        TerminalRow {
            cells: vec![
                TerminalCell {
                    text: "b".to_owned(),
                    ..Default::default()
                };
                4
            ],
            wrapped: false,
        },
    ];
    screen
        .apply_delta(&TerminalDelta {
            revision: 1,
            size: screen.size,
            changed_rows: Vec::new(),
            cursor: screen.cursor,
            modes: screen.modes,
            scrollback: Some(TerminalScrollbackDelta {
                reset: false,
                dropped: 1,
                rows: vec![TerminalRow {
                    cells: vec![
                        TerminalCell {
                            text: "c".to_owned(),
                            ..Default::default()
                        };
                        4
                    ],
                    wrapped: false,
                }],
            }),
        })
        .unwrap();
    assert_eq!(
        screen
            .scrollback
            .iter()
            .map(TerminalRow::plain_text)
            .collect::<Vec<_>>(),
        vec!["bbbb", "cccc"]
    );

    screen
        .apply_delta(&TerminalDelta {
            revision: 2,
            size: screen.size,
            changed_rows: Vec::new(),
            cursor: screen.cursor,
            modes: screen.modes,
            scrollback: Some(TerminalScrollbackDelta {
                reset: true,
                dropped: 0,
                rows: Vec::new(),
            }),
        })
        .unwrap();
    assert!(screen.scrollback.is_empty());
}
