//! Host の Document / ファイル変更 event を Window の再同期通知へ変換する。
//!
//! 購読が切れたら再同期を促し、少し待って購読し直す。
//! `HostDocuments` が破棄されたら `Weak` の upgrade に失敗して終了する。

use std::{
    sync::{Weak, mpsc},
    time::Duration,
};

use super::DocumentChanges;
use crate::client::Client;

/// 購読イベントの受信待ちタイムアウト。破棄確認の間隔を兼ねる。
const DOCUMENT_EVENT_POLL: Duration = Duration::from_millis(250);

/// 転送するイベントの種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Relay {
    /// 再同期を促す。
    Notify,
    /// 再同期を促して購読を張り直す。
    Resync,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RelayPoll {
    Event(Relay),
    Idle,
    Closed,
}

/// Host イベントを再同期通知へ変換する。対象外は `None`。
fn relay_event(body: &protocol_wire::EventBody) -> Option<Relay> {
    match body {
        protocol_wire::EventBody::DocumentEdited { .. }
        | protocol_wire::EventBody::DocumentSaved { .. }
        | protocol_wire::EventBody::DocumentReplaced { .. }
        | protocol_wire::EventBody::DocumentClosed { .. }
        | protocol_wire::EventBody::DocumentOwner { .. }
        | protocol_wire::EventBody::WorkspaceChanged { .. }
        | protocol_wire::EventBody::FilesChanged { .. } => Some(Relay::Notify),
        protocol_wire::EventBody::SnapshotRequired { .. } => Some(Relay::Resync),
        _ => None,
    }
}

/// 購読を開始した直後に再同期を促してから、イベントを転送する。
pub(super) fn relay_subscription(
    changes: &Weak<DocumentChanges>,
    mut next: impl FnMut() -> RelayPoll,
) {
    // 購読開始前の変更を回収する。
    publish_changes(changes);
    relay_events(changes, &mut next);
}

/// 購読が続く間、イベントを通知へ変換する。
///
/// 受信待ち中も `Weak` の破棄を確認できるよう、呼び出し側は timeout 付きで待つ。
pub(super) fn relay_events(changes: &Weak<DocumentChanges>, next: &mut impl FnMut() -> RelayPoll) {
    loop {
        if changes.upgrade().is_none() {
            return;
        }
        match next() {
            RelayPoll::Event(Relay::Notify) => publish_changes(changes),
            RelayPoll::Event(Relay::Resync) => {
                publish_changes(changes);
                return;
            }
            RelayPoll::Idle => {}
            RelayPoll::Closed => return,
        }
    }
}

/// 購読区間の受信処理。`Open` は購読開始、`None` は購読失敗を表す。
pub(super) type RelayPoller = Box<dyn FnMut() -> RelayPoll>;

/// 1 回の購読区間を処理する。
///
/// 購読に成功したら開始直後に再同期を促し、区間が終わったら再度促す。
pub(super) fn relay_once(
    changes: &Weak<DocumentChanges>,
    open: &mut impl FnMut() -> Option<RelayPoller>,
) {
    if let Some(mut next) = open() {
        relay_subscription(changes, &mut next);
    }
    publish_changes(changes);
}

pub(super) fn forward_document_events(client: Client, changes: Weak<DocumentChanges>) {
    std::thread::spawn(move || {
        loop {
            // 受信待ちの間に強参照を保持しない。破棄済みなら即座に終了する。
            if changes.upgrade().is_none() {
                return;
            }
            relay_once(&changes, &mut || {
                client.subscribe().ok().map(|receiver| {
                    Box::new(move || match receiver.recv_timeout(DOCUMENT_EVENT_POLL) {
                        Ok(event) => match relay_event(&event.body) {
                            Some(relay) => RelayPoll::Event(relay),
                            None => RelayPoll::Idle,
                        },
                        Err(mpsc::RecvTimeoutError::Timeout) => RelayPoll::Idle,
                        Err(mpsc::RecvTimeoutError::Disconnected) => RelayPoll::Closed,
                    }) as RelayPoller
                })
            });
            if changes.upgrade().is_none() {
                return;
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

/// 破棄済みなら何もしない。強参照は通知の間だけ保持する。
pub(super) fn publish_changes(changes: &Weak<DocumentChanges>) {
    if let Some(changes) = changes.upgrade() {
        changes.publish();
    }
}
