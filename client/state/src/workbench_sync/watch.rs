use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc,
};

use protocol_types::workbench::ConversationViewState;

/// 別Clientが保存したWorkbenchをUIへ渡すための共有スロット。
#[derive(Clone, Default)]
pub struct WorkbenchWatch {
    revision: Arc<AtomicU64>,
    view: Arc<Mutex<Option<ConversationViewState>>>,
    listeners: Arc<Mutex<Vec<mpsc::Sender<u64>>>>,
}

impl WorkbenchWatch {
    pub fn new() -> Self {
        Self {
            revision: Arc::new(AtomicU64::new(u64::MAX)),
            view: Arc::new(Mutex::new(None)),
            listeners: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// 新しいrevisionの通知を受け取る。UIはblocking受信をworker threadへ任せる。
    pub fn subscribe(&self) -> mpsc::Receiver<u64> {
        let (sender, receiver) = mpsc::channel();
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.push(sender);
        }
        receiver
    }

    pub fn publish(&self, revision: u64, view: ConversationViewState) {
        if let Ok(mut slot) = self.view.lock() {
            *slot = Some(view);
            self.revision.store(revision, Ordering::Release);
            if let Ok(mut listeners) = self.listeners.lock() {
                listeners.retain(|listener| listener.send(revision).is_ok());
            }
        }
    }

    pub fn take_if_changed(&self, last: u64) -> Option<(u64, ConversationViewState)> {
        let revision = self.revision();
        if revision == last || revision == u64::MAX {
            return None;
        }
        let view = self.view.lock().ok()?.clone()?;
        Some((revision, view))
    }
}
