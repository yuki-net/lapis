use super::*;
use protocol_types::terminal::TerminalScreen;
use std::time::{Duration, Instant};

#[test]
fn default_profiles_are_platform_specific_and_have_a_default() {
    let profiles = default_profiles();
    assert!(!profiles.profiles.is_empty());
    let default = profiles.default.as_ref().expect("default profile is set");
    assert!(
        profiles
            .profiles
            .iter()
            .any(|profile| &profile.id == default),
        "default profile must be published"
    );
}

#[test]
fn terminal_reader_preserves_vt_utf8_boundaries_and_arbitrary_bytes() {
    struct ChunkedReader {
        chunks: Vec<Vec<u8>>,
    }

    impl Read for ChunkedReader {
        fn read(&mut self, target: &mut [u8]) -> std::io::Result<usize> {
            let Some(chunk) = self.chunks.first_mut() else {
                return Ok(0);
            };
            let length = chunk.len().min(target.len());
            target[..length].copy_from_slice(&chunk[..length]);
            chunk.drain(..length);
            if chunk.is_empty() {
                self.chunks.remove(0);
            }
            Ok(length)
        }
    }

    let (sender, receiver) = mpsc::channel();
    read_terminal_stream(
        ChunkedReader {
            chunks: vec![
                b"\x1b[31mred".to_vec(),
                b"\x1b[2;4H\x1b[2J".to_vec(),
                vec![0xe3],
                vec![0x81, 0x82, 0xff, 0x00],
            ],
        },
        sender,
        || {},
    );

    let mut output = Vec::new();
    for event in receiver {
        if let RawTerminalEvent::Output(data) = event {
            output.extend(data);
        }
    }
    assert_eq!(output, b"\x1b[31mred\x1b[2;4H\x1b[2J\xe3\x81\x82\xff\x00");
}

#[test]
fn reader_notifies_for_each_received_chunk() {
    struct FixedReader {
        data: Vec<u8>,
    }

    impl Read for FixedReader {
        fn read(&mut self, target: &mut [u8]) -> std::io::Result<usize> {
            if self.data.is_empty() {
                return Ok(0);
            }
            let length = self.data.len().min(target.len());
            target[..length].copy_from_slice(&self.data[..length]);
            self.data.drain(..length);
            Ok(length)
        }
    }

    let (sender, _receiver) = mpsc::channel();
    let notifications = std::cell::Cell::new(0);
    read_terminal_stream(
        FixedReader {
            data: b"echo\n".to_vec(),
        },
        sender,
        || notifications.set(notifications.get() + 1),
    );

    assert_eq!(
        notifications.get(),
        1,
        "受信した chunk ごとに Runtime へ起床通知を送る"
    );
}

#[test]
fn change_receiver_is_only_handed_out_once() {
    let backend = LocalTerminalBackend::default();

    assert!(backend.changes().is_some());
    assert!(
        backend.changes().is_none(),
        "変更通知の receiver は 1 度だけ取得できる"
    );
}

#[test]
fn terminal_pty_accepts_input_and_returns_output() {
    let backend = LocalTerminalBackend::default();
    let mut changes = backend
        .changes()
        .expect("local terminal must publish change notifications");
    let id = backend.start(Path::new("."), 100, 30).unwrap();
    let resize = backend.resize_delta(&id, 120, 32).unwrap();
    let mut screen = TerminalScreen::empty(resize.size);
    screen.apply_delta(&resize).unwrap();
    let command = if cfg!(windows) {
        "Write-Output ('snowfairy-terminal-' + 'smoke')\r"
    } else {
        "printf 'snowfairy-terminal-%s\\n' smoke\n"
    };
    backend
        .input(&id, &TerminalInput::Text(command.to_owned()))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut output = String::new();
    let mut sequences = Vec::new();
    while Instant::now() < deadline {
        for event in backend.drain(&id).unwrap() {
            if let TerminalEvent::Delta(delta) = event {
                sequences.push(delta.revision);
                screen.apply_delta(&delta).unwrap();
                output = screen.plain_text();
            }
        }
        if output.contains("snowfairy-terminal-smoke") {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let notified = Instant::now() + Duration::from_secs(1);
    loop {
        match changes.try_recv() {
            Ok(()) => break,
            Err(error) if !error.is_empty() => {
                panic!("terminal change stream closed unexpectedly");
            }
            Err(_) if Instant::now() >= notified => {
                panic!("terminal output did not notify the runtime");
            }
            Err(_) => thread::sleep(Duration::from_millis(10)),
        }
    }
    backend.terminate(&id).unwrap();
    assert!(
        output.contains("snowfairy-terminal-smoke"),
        "output: {output:?}"
    );
    assert!(
        sequences.windows(2).all(|pair| pair[0] < pair[1]),
        "output sequences: {sequences:?}"
    );
}
