use super::quic::reconnect_delay;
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
