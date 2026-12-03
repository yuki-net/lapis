use super::*;

fn output(bytes: &[u8], next: u64, lost_before: Option<u64>) -> v1::ReadResponse {
    v1::ReadResponse {
        bytes: bytes.to_vec(),
        next,
        lost_before,
        exit: None,
        read_error: None,
        write_error: None,
        owner: None,
    }
}

#[test]
fn output_cursor_rejects_stale_lost_and_malformed_output() {
    let mut cursor = OutputCursor::new("pty-1".into());
    let (first, request) = cursor.begin(32, 100).unwrap();
    assert_eq!((request.id.as_str(), request.offset), ("pty-1", 0));
    assert!(matches!(cursor.begin(32, 100), Err(ReadError::Pending)));
    cursor.cancel();
    let (second, _) = cursor.begin(32, 100).unwrap();
    assert_eq!(
        cursor.accept(first, output(b"old", 3, None)),
        Err(ReadError::Stale)
    );
    assert_eq!(
        cursor
            .accept(second, output(b"abc", 3, None))
            .unwrap()
            .bytes,
        b"abc"
    );
    assert_eq!(cursor.offset(), 0);
    assert!(matches!(cursor.begin(32, 100), Err(ReadError::Pending)));
    assert_eq!(cursor.commit(first), Err(ReadError::Stale));
    cursor.commit(second).unwrap();
    assert_eq!(cursor.offset(), 3);
    let (third, request) = cursor.begin(32, 100).unwrap();
    assert_eq!(request.offset, 3);
    assert_eq!(
        cursor.accept(third, output(b"x", 9, Some(8))),
        Err(ReadError::OutputLost {
            expected: 3,
            available_from: 8
        })
    );
    assert_eq!(cursor.offset(), 3);
    let (fourth, _) = cursor.begin(32, 100).unwrap();
    assert_eq!(
        cursor.accept(fourth, output(b"x", 10, Some(8))),
        Err(ReadError::InvalidResponse)
    );
    assert_eq!(cursor.offset(), 3);
    let (fifth, _) = cursor.begin(32, 100).unwrap();
    assert_eq!(
        cursor.accept(fifth, output(b"de", 5, None)).unwrap().bytes,
        b"de"
    );
    cursor.commit(fifth).unwrap();
    assert_eq!(cursor.offset(), 5);
    assert!(matches!(cursor.begin(0, 0), Err(ReadError::InvalidRequest)));
    assert!(matches!(
        cursor.begin(1, v1::MAX_READ_WAIT_MS + 1),
        Err(ReadError::InvalidRequest)
    ));
    let (sixth, _) = cursor.begin(1, 0).unwrap();
    assert_eq!(
        cursor.accept(sixth, output(b"fg", 7, None)),
        Err(ReadError::InvalidResponse)
    );
    assert_eq!(cursor.offset(), 5);
    let (seventh, _) = cursor.begin(2, 0).unwrap();
    cursor.accept(seventh, output(b"fg", 7, None)).unwrap();
    cursor.cancel();
    assert_eq!(cursor.commit(seventh), Err(ReadError::Stale));
    assert_eq!(cursor.offset(), 5);
    assert_eq!(cursor.begin(2, 0).unwrap().1.offset, 5);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_renderer_applies_only_contiguous_extension_output() {
    let mut renderer = NativeRenderer::new(
        "pty-1".into(),
        protocol_types::terminal::TerminalSize::new(20, 3),
        Box::new(std::io::sink()),
        v1::PtyFlavor::Posix,
    );
    let (ticket, request) = renderer.begin(32, 0).unwrap();
    assert_eq!(request.offset, 0);
    let applied = renderer.accept(ticket, output(b"hello", 5, None)).unwrap();
    assert!(applied.delta.is_some());
    assert!(renderer.snapshot().plain_text().contains("hello"));
    let before = renderer.snapshot().clone();
    let (ticket, request) = renderer.begin(32, 0).unwrap();
    assert_eq!(request.offset, 5);
    assert!(matches!(
        renderer.accept(ticket, output(b"x", 11, Some(10))),
        Err(ReadError::OutputLost {
            expected: 5,
            available_from: 10
        })
    ));
    assert_eq!(renderer.snapshot(), &before);
    let (ticket, request) = renderer.begin(32, 0).unwrap();
    assert_eq!(request.offset, 5);
    renderer
        .accept(ticket, output(b" world", 11, None))
        .unwrap();
    assert!(renderer.snapshot().plain_text().contains("hello world"));
}

#[test]
fn portable_renderer_checks_order_and_replies_to_cursor_queries() {
    let mut renderer = PortableRenderer::new(
        "pty-1".into(),
        protocol_types::terminal::TerminalSize::new(20, 3),
    )
    .unwrap();
    let (ticket, _) = renderer.begin(32, 0).unwrap();
    let applied = renderer
        .accept(ticket, output(b"abc\x1b[6n", 7, None))
        .unwrap();
    assert_eq!(applied.reply, b"\x1b[1;4R");
    assert!(applied.screen.plain_text().contains("abc"));
    let (ticket, request) = renderer.begin(32, 0).unwrap();
    assert_eq!(request.offset, 7);
    assert!(matches!(
        renderer.accept(ticket, output(b"x", 21, Some(20))),
        Err(ReadError::OutputLost { .. })
    ));
    let (ticket, request) = renderer.begin(32, 0).unwrap();
    assert_eq!(request.offset, 7);
    assert!(
        renderer
            .accept(ticket, output(b"d", 8, None))
            .unwrap()
            .screen
            .plain_text()
            .contains("abcd")
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn portable_input_matches_native_for_common_keys() {
    use protocol_types::terminal::{
        TerminalInput, TerminalKey, TerminalKeyEvent, TerminalModifiers,
    };
    use std::{
        io::{self, Write},
        sync::mpsc,
        time::Duration,
    };
    struct Capture(mpsc::Sender<Vec<u8>>);
    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.send(bytes.to_vec()).map_err(io::Error::other)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let (sender, receiver) = mpsc::channel();
    let size = protocol_types::terminal::TerminalSize::new(80, 24);
    let conpty = cfg!(windows);
    let mut native = protocol_terminal_renderer::TerminalEngine::with_conpty_quirks(
        size,
        Box::new(Capture(sender)),
        conpty,
    );
    let portable =
        protocol_terminal_renderer::portable::Renderer::with_conpty(size, conpty).unwrap();
    let key = |key, modifiers| TerminalInput::Key(TerminalKeyEvent { key, modifiers });
    let control = TerminalModifiers {
        control: true,
        ..Default::default()
    };
    let alt = TerminalModifiers {
        alt: true,
        ..Default::default()
    };
    let shift = TerminalModifiers {
        shift: true,
        ..Default::default()
    };
    let inputs = [
        key(TerminalKey::Character("c".into()), control),
        key(TerminalKey::Character(" ".into()), control),
        key(TerminalKey::Backspace, alt),
        key(TerminalKey::Tab, shift),
        key(TerminalKey::Tab, control),
        key(TerminalKey::Tab, alt),
        key(TerminalKey::ArrowUp, Default::default()),
        key(TerminalKey::ArrowUp, alt),
        key(TerminalKey::ArrowUp, control),
        key(TerminalKey::ArrowDown, shift),
        key(TerminalKey::Home, Default::default()),
        key(TerminalKey::Home, alt),
        key(TerminalKey::Delete, Default::default()),
        key(TerminalKey::Insert, shift),
        key(TerminalKey::Function(1), Default::default()),
        key(TerminalKey::Function(2), alt),
        key(TerminalKey::Function(5), control),
        TerminalInput::Paste("one\ntwo".into()),
    ];
    for input in inputs {
        native.input(&input).unwrap();
        let expected = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(portable.input(&input).unwrap(), expected, "{input:?}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn native_renderer_answers_remote_pty_cursor_queries() {
    struct Capture(std::sync::mpsc::Sender<Vec<u8>>);
    impl std::io::Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.send(bytes.to_vec()).map_err(std::io::Error::other)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut renderer = NativeRenderer::new(
        "pty-1".into(),
        protocol_types::terminal::TerminalSize::new(20, 3),
        Box::new(Capture(sender)),
        v1::PtyFlavor::Conpty,
    );
    let (ticket, _) = renderer.begin(32, 0).unwrap();
    renderer
        .accept(ticket, output(b"\x1b[6n", 4, None))
        .unwrap();
    assert_eq!(
        receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap(),
        b"\x1b[1;1R"
    );
}
