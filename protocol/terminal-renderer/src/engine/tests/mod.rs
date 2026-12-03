use super::*;
use protocol_types::terminal::TerminalKeyEvent;
use std::time::Duration;

mod basic;
mod keyboard;
mod screen;
mod scrollback;

struct Capture(mpsc::Sender<Vec<u8>>);
impl Write for Capture {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.send(data.to_vec()).map_err(io::Error::other)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn engine() -> (TerminalEngine, mpsc::Receiver<Vec<u8>>) {
    let (sender, receiver) = mpsc::channel();
    (
        TerminalEngine::new(TerminalSize::new(40, 4), Box::new(Capture(sender))),
        receiver,
    )
}

fn key(key: TerminalKey, modifiers: TerminalModifiers) -> TerminalInput {
    TerminalInput::Key(TerminalKeyEvent { key, modifiers })
}
