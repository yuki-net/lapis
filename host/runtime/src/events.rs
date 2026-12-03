use std::{sync::mpsc, time::Duration};

use protocol_wire::EventEnvelope;

pub trait BackendEventSink: Send + Sync + 'static {
    /// falseは購読を継続できず、Snapshot再同期が必要であることを表す。
    fn try_send(&self, event: EventEnvelope) -> bool;
}

pub struct BackendEventReceiver {
    pub(crate) receiver: mpsc::Receiver<EventEnvelope>,
    /// 購読を作った接続を購読の寿命まで保持する。Embedded の Client は Drop で
    /// Session を切断するため、receiver より先に落ちてはならない。
    _keep_alive: Option<Box<dyn Send>>,
}

impl BackendEventReceiver {
    pub fn from_receiver(receiver: mpsc::Receiver<EventEnvelope>) -> Self {
        Self {
            receiver,
            _keep_alive: None,
        }
    }

    /// receiver と一緒に保持する値（接続そのものなど）を紐づける。
    pub fn keep_alive<T: Send + 'static>(mut self, value: T) -> Self {
        self._keep_alive = Some(Box::new(value));
        self
    }
    pub fn recv(&self) -> Result<EventEnvelope, mpsc::RecvError> {
        self.receiver.recv()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<EventEnvelope, mpsc::RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }

    pub fn try_recv(&self) -> Result<EventEnvelope, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }
}
