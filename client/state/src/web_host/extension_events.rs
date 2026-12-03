//! Host の共通 event を、拡張の client 実装へ分配する。
//!
//! Desktop は Workspace ごとの event 購読を拡張へ渡すが、Web は接続ごとに 1 本の
//! event stream しか持たない。ここで同じ stream を複製し、拡張側の購読に渡す。
//! 配列は Host の連番をそのまま保つため、購読側で欠落を検出できる。

use std::cell::RefCell;

use futures_channel::mpsc;
use protocol_wire::EventEnvelope;

thread_local! {
    static SUBSCRIBERS: RefCell<Vec<mpsc::UnboundedSender<EventEnvelope>>> =
        const { RefCell::new(Vec::new()) };
}

/// 接続中の Host が配る event の購読を追加する。
pub fn extension_events() -> Option<mpsc::UnboundedReceiver<EventEnvelope>> {
    let connected = super::session::BACKEND.with(|backend| backend.borrow().is_some());
    if !connected {
        return None;
    }
    let (sender, receiver) = mpsc::unbounded();
    SUBSCRIBERS.with(|subscribers| subscribers.borrow_mut().push(sender));
    Some(receiver)
}

/// 1 本の event を、同じ接続の購読へ渡す。受け取り側が消えた購読は捨てる。
pub(super) fn forward(event: &EventEnvelope, generation: u64) {
    if super::session::connection_generation() != generation {
        return;
    }
    SUBSCRIBERS.with(|subscribers| {
        subscribers
            .borrow_mut()
            .retain(|subscriber| subscriber.unbounded_send(event.clone()).is_ok());
    });
}

/// 終了した接続の購読だけを閉じる。新しい接続の購読を消さない。
pub(super) fn disconnect(generation: u64) {
    if super::session::connection_generation() != generation {
        return;
    }
    SUBSCRIBERS.with(|subscribers| subscribers.borrow_mut().clear());
}

/// 接続を置き換える直前に、以前の購読を全て閉じる。
pub(super) fn clear() {
    SUBSCRIBERS.with(|subscribers| subscribers.borrow_mut().clear());
}
