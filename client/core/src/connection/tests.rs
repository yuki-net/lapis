use super::quic::reconnect_delay;
use super::session::ReconnectBackoff;
use super::{ClientLimits, RequestReply};
use std::time::Duration;

#[test]
fn cancelled_async_request_is_detected_before_dispatch() {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let reply = RequestReply::Async(sender);
    assert!(!reply.is_cancelled());
    drop(receiver);
    assert!(reply.is_cancelled());
}

#[test]
fn reconnect_delay_backs_off_without_exceeding_the_cap() {
    assert_eq!(reconnect_delay(0), Duration::from_secs(1));
    assert_eq!(reconnect_delay(1), Duration::from_secs(2));
    assert_eq!(reconnect_delay(5), Duration::from_secs(30));
    assert_eq!(reconnect_delay(10), Duration::from_secs(30));
    assert_eq!(
        ClientLimits::default().request_timeout,
        Duration::from_secs(30)
    );
}

/// 再接続の期限は一度決めたら command の処理では動かさない。数え直すと、購読要求が
/// 届き続ける限り再接続されない。
#[test]
fn reconnect_deadline_is_kept_across_commands() {
    let mut backoff = ReconnectBackoff::default();
    let first = backoff.deadline();
    assert!(backoff.waiting());
    assert_eq!(backoff.deadline(), first, "期限を数え直している");
    assert_eq!(backoff.deadline(), first, "期限を数え直している");

    // 失敗すると試行回数が増え、次はより後ろの期限になる。
    backoff.failed();
    assert!(!backoff.waiting(), "失敗後は新しい期限を決め直す");
    let after_failure = backoff.deadline();
    assert!(after_failure > first);

    // 成功すると待機状態から抜け、次は最短の待ちへ戻る。
    backoff.succeeded();
    assert!(!backoff.waiting());
    assert!(backoff.deadline() < after_failure);
}

/// 再試行を止めたら（認証拒否・明示的な切断）待機中として扱わない。
#[test]
fn suspended_backoff_does_not_report_waiting() {
    let mut backoff = ReconnectBackoff::default();
    let _ = backoff.deadline();
    backoff.suspend();
    assert!(!backoff.waiting());
}
