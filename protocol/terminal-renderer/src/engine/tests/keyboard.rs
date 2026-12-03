use super::*;

#[test]
fn official_keyboard_encoding_covers_semantic_keys_and_modifiers() {
    let cases = [
        (
            TerminalKey::Character("c".into()),
            TerminalModifiers {
                control: true,
                ..Default::default()
            },
            b"\x03".as_slice(),
        ),
        (
            TerminalKey::Character(" ".into()),
            TerminalModifiers {
                control: true,
                ..Default::default()
            },
            b"\x00",
        ),
        (
            TerminalKey::Backspace,
            TerminalModifiers {
                alt: true,
                ..Default::default()
            },
            b"\x1b\x7f",
        ),
        (
            TerminalKey::Tab,
            TerminalModifiers {
                shift: true,
                ..Default::default()
            },
            b"\x1b[Z",
        ),
        (
            TerminalKey::ArrowUp,
            TerminalModifiers::default(),
            b"\x1b[A",
        ),
        (
            TerminalKey::ArrowUp,
            TerminalModifiers {
                alt: true,
                ..Default::default()
            },
            b"\x1b[1;3A",
        ),
        (
            TerminalKey::ArrowUp,
            TerminalModifiers {
                control: true,
                ..Default::default()
            },
            b"\x1b[1;5A",
        ),
        (TerminalKey::Home, TerminalModifiers::default(), b"\x1b[H"),
        (TerminalKey::End, TerminalModifiers::default(), b"\x1b[F"),
        (
            TerminalKey::Insert,
            TerminalModifiers::default(),
            b"\x1b[2~",
        ),
        (
            TerminalKey::Delete,
            TerminalModifiers::default(),
            b"\x1b[3~",
        ),
        (
            TerminalKey::PageUp,
            TerminalModifiers::default(),
            b"\x1b[5~",
        ),
        (
            TerminalKey::PageDown,
            TerminalModifiers::default(),
            b"\x1b[6~",
        ),
        (TerminalKey::Enter, TerminalModifiers::default(), b"\r"),
        (
            TerminalKey::Backspace,
            TerminalModifiers::default(),
            b"\x7f",
        ),
        (TerminalKey::Tab, TerminalModifiers::default(), b"\t"),
        (
            TerminalKey::Function(5),
            TerminalModifiers {
                control: true,
                ..Default::default()
            },
            b"\x1b[15;5~",
        ),
    ];
    for (code, modifiers, expected) in cases {
        let (mut engine, writes) = engine();
        engine.input(&key(code.clone(), modifiers)).unwrap();
        assert_eq!(
            writes.recv_timeout(Duration::from_secs(5)).unwrap(),
            expected,
            "{code:?} {modifiers:?}"
        );
    }
}

#[test]
fn official_encoder_handles_function_keys_and_application_cursor_home_end() {
    let expected: [&[u8]; 12] = [
        b"\x1bOP",
        b"\x1bOQ",
        b"\x1bOR",
        b"\x1bOS",
        b"\x1b[15~",
        b"\x1b[17~",
        b"\x1b[18~",
        b"\x1b[19~",
        b"\x1b[20~",
        b"\x1b[21~",
        b"\x1b[23~",
        b"\x1b[24~",
    ];
    let (mut engine, writes) = engine();
    for (index, expected) in expected.iter().enumerate() {
        engine
            .input(&key(
                TerminalKey::Function(index as u8 + 1),
                Default::default(),
            ))
            .unwrap();
        assert_eq!(
            writes.recv_timeout(Duration::from_secs(5)).unwrap(),
            *expected
        );
    }
    engine.process(b"\x1b[?1h");
    for (code, expected) in [
        (TerminalKey::Home, b"\x1bOH"),
        (TerminalKey::End, b"\x1bOF"),
    ] {
        engine.input(&key(code, Default::default())).unwrap();
        assert_eq!(
            writes.recv_timeout(Duration::from_secs(5)).unwrap(),
            expected
        );
    }
}

#[test]
fn official_encoder_handles_kitty_and_paste_and_committed_ime_text() {
    let (mut engine, writes) = engine();
    // Kitty keyboard modeを有効にする。
    // Ctrl+文字は制御文字としてエンコードされる（CSI-uにはならない）。
    engine.process(b"\x1b[>u");
    engine
        .input(&key(
            TerminalKey::Character("c".into()),
            TerminalModifiers {
                control: true,
                ..Default::default()
            },
        ))
        .unwrap();
    assert_eq!(
        writes.recv_timeout(Duration::from_secs(5)).unwrap(),
        b"\x03"
    );
    // bracketed paste
    engine.process(b"\x1b[?2004h");
    engine
        .input(&TerminalInput::Paste("paste\x1b[201~".into()))
        .unwrap();
    assert_eq!(
        writes.recv_timeout(Duration::from_secs(5)).unwrap(),
        b"\x1b[200~paste\x1b[201~"
    );
    // IME確定テキストはraw byteとして送出される。
    let text = "日本語";
    engine.input(&TerminalInput::Text(text.into())).unwrap();
    let mut actual = Vec::new();
    while actual.len() < text.len() {
        actual.extend(writes.recv_timeout(Duration::from_secs(5)).unwrap());
    }
    assert_eq!(actual, text.as_bytes());
}

struct FailWriter {
    flush: bool,
    attempted: mpsc::Sender<()>,
}
impl Write for FailWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if !self.flush {
            let _ = self.attempted.send(());
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "reply write failure",
            ));
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        let _ = self.attempted.send(());
        Err(io::Error::new(
            io::ErrorKind::BrokenPipe,
            "reply flush failure",
        ))
    }
}

#[test]
fn reply_write_and_flush_failures_do_not_lose_delta_or_revision() {
    for flush in [false, true] {
        let (attempted, received) = mpsc::channel();
        let mut engine = TerminalEngine::new(
            TerminalSize::new(40, 4),
            Box::new(FailWriter { flush, attempted }),
        );
        let first = engine.process(b"before\x1b[6n");
        let mut screen = TerminalScreen::empty(first.size);
        screen.apply_delta(&first).unwrap();
        received.recv_timeout(Duration::from_secs(5)).unwrap();
        // writerの完了通知とfailure通知を同期して確認する。
        let failure = engine
            .failures
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(failure.contains("reply"));
        let next = engine.process(b"after");
        assert_eq!(next.revision, first.revision + 1);
        screen.apply_delta(&next).unwrap();
        assert!(screen.plain_text().contains("beforeafter"));
        // scrollbackは空なので、比較時に除外する
        let mut expected_screen = engine.screen();
        expected_screen.scrollback.clear();
        screen.scrollback.clear();
        assert_eq!(screen, expected_screen);
    }
}
