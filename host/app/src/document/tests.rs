use std::time::Duration;

use super::DocumentChanges;
use super::relay::{
    Relay, RelayPoll, publish_changes, relay_events, relay_once, relay_subscription,
};

#[test]
fn publish_notifies_all_subscribers_and_coalesces_when_full() {
    let changes = DocumentChanges::default();
    let first = changes.subscribe();
    let second = changes.subscribe();
    changes.publish();
    assert!(first.recv_timeout(Duration::from_millis(100)).is_ok());
    assert!(second.recv_timeout(Duration::from_millis(100)).is_ok());
    // 満杯の購読は 1 件にまとめ、切断扱いにしない。
    changes.publish();
    changes.publish();
    assert!(first.recv_timeout(Duration::from_millis(100)).is_ok());
    changes.publish();
    assert!(first.recv_timeout(Duration::from_millis(100)).is_ok());
}

#[test]
fn publish_via_weak_does_not_retain_the_sink() {
    let changes = std::sync::Arc::new(DocumentChanges::default());
    let weak = std::sync::Arc::downgrade(&changes);
    publish_changes(&weak);
    assert_eq!(std::sync::Arc::strong_count(&changes), 1);
    drop(changes);
    assert!(weak.upgrade().is_none());
}

#[test]
fn dropped_subscribers_are_removed_on_publish() {
    let changes = DocumentChanges::default();
    let receiver = changes.subscribe();
    drop(receiver);
    changes.publish();
    assert!(changes.senders.lock().unwrap().is_empty());
}

#[test]
fn subscription_start_requests_a_snapshot() {
    let changes = std::sync::Arc::new(DocumentChanges::default());
    let receiver = changes.subscribe();
    let weak = std::sync::Arc::downgrade(&changes);
    relay_subscription(&weak, || RelayPoll::Closed);
    assert!(
        receiver.recv_timeout(Duration::from_millis(100)).is_ok(),
        "購読開始時に再同期を促す"
    );
}

#[test]
fn resync_notifies_and_stops() {
    let changes = std::sync::Arc::new(DocumentChanges::default());
    let receiver = changes.subscribe();
    let weak = std::sync::Arc::downgrade(&changes);
    let mut steps = vec![RelayPoll::Event(Relay::Resync)].into_iter();
    relay_events(&weak, &mut || {
        steps.next().unwrap_or_else(|| panic!("resync で終了する"))
    });
    assert!(
        receiver.recv_timeout(Duration::from_millis(100)).is_ok(),
        "resync でも再同期を促す"
    );
    assert!(receiver.try_recv().is_err(), "通知は 1 回にまとめる");
}

#[test]
fn resync_resubscribes_and_notifies_after_success() {
    let changes = std::sync::Arc::new(DocumentChanges::default());
    let weak = std::sync::Arc::downgrade(&changes);
    let opens = std::cell::Cell::new(0);
    let mut open = || {
        opens.set(opens.get() + 1);
        if opens.get() == 1 {
            let mut steps = vec![RelayPoll::Event(Relay::Resync)].into_iter();
            Some(
                Box::new(move || steps.next().unwrap_or_else(|| panic!("resync で終了する")))
                    as super::relay::RelayPoller,
            )
        } else {
            // 再購読。購読直後の通知を受け取ってから終了する。
            let receiver = changes.subscribe();
            Some(Box::new(move || {
                assert!(receiver.try_recv().is_ok(), "再購読成功直後に再同期を促す");
                RelayPoll::Closed
            }) as super::relay::RelayPoller)
        }
    };
    // 1 回目は resync で購読区間が終わる。
    relay_once(&weak, &mut open);
    assert_eq!(opens.get(), 1);
    // 2 回目は再購読し、購読中の通知を検証する。
    relay_once(&weak, &mut open);
    assert_eq!(opens.get(), 2, "resync 後に購読し直す");
}

#[test]
fn relay_loop_stops_when_the_owner_is_dropped_while_waiting() {
    let changes = std::sync::Arc::new(DocumentChanges::default());
    let weak = std::sync::Arc::downgrade(&changes);
    let mut owner = Some(changes);
    let calls = std::cell::Cell::new(0);
    relay_events(&weak, &mut || {
        calls.set(calls.get() + 1);
        if calls.get() == 1 {
            // 受信待ち中に相当するタイミングで破棄する。
            drop(owner.take());
        }
        RelayPoll::Idle
    });
    // 受信待ち中に破棄したら、次の確認でループを抜ける（追加の待機をしない）。
    assert_eq!(calls.get(), 1, "破棄後の再待機は行わない");
    assert!(weak.upgrade().is_none());
}
