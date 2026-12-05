//! Host event を UI の同期購読へ渡す stream。

use super::*;

/// Git の event を流すストリーム。`recv_timeout` はブラウザーを止めない。
pub(crate) struct WebGitStream {
    events: mpsc::UnboundedReceiver<EventEnvelope>,
    resync: Arc<AtomicBool>,
}

impl WebGitStream {
    pub(crate) fn new(
        events: mpsc::UnboundedReceiver<EventEnvelope>,
        resync: Arc<AtomicBool>,
    ) -> Self {
        Self { events, resync }
    }
}

impl client_state::ExtensionEventStream for WebGitStream {
    fn recv_timeout(&mut self, _: Duration) -> Result<Option<EventEnvelope>, String> {
        match self.events.try_recv() {
            Ok(event) => Ok(Some(event)),
            Err(error) if error.is_empty() => Ok(None),
            Err(_) => Err("Git event stream が切断されました".to_owned()),
        }
    }

    fn take_resync(&mut self) -> bool {
        self.resync.swap(false, Ordering::AcqRel)
    }
}
