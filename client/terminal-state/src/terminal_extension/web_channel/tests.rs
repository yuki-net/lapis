//! `WebTerminalChannel` の test。fake wire と手動 executor で actor を決定的に進める。

use super::*;
use futures::executor::LocalPool;
use protocol_types::terminal::{TerminalProfile, TerminalProfiles};
use std::cell::Cell;
use std::collections::HashMap;
use std::task::{Poll, Waker};

type Handler = Box<dyn FnMut(&TerminalRequest) -> Result<TerminalResponse, String>>;

struct FakeWire {
    caller: Option<String>,
    current: Cell<bool>,
    requests: RefCell<Vec<TerminalRequest>>,
    handler: RefCell<Handler>,
}

impl FakeWire {
    fn new(
        caller: Option<&str>,
        handler: impl FnMut(&TerminalRequest) -> Result<TerminalResponse, String> + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            caller: caller.map(str::to_owned),
            current: Cell::new(true),
            requests: RefCell::new(Vec::new()),
            handler: RefCell::new(Box::new(handler)),
        })
    }

    fn requests(&self) -> Vec<TerminalRequest> {
        self.requests.borrow().clone()
    }

    fn count(&self, matches: impl Fn(&TerminalRequest) -> bool) -> usize {
        self.requests()
            .iter()
            .filter(|request| matches(request))
            .count()
    }

    fn set_current(&self, current: bool) {
        self.current.set(current);
    }
}

impl WebTerminalWire for FakeWire {
    fn request(&self, request: TerminalRequest) -> BoxFuture<'_, Result<TerminalResponse, String>> {
        self.requests.borrow_mut().push(request.clone());
        let result = (self.handler.borrow_mut())(&request);
        Box::pin(async move { result })
    }

    fn caller_id(&self) -> Option<String> {
        self.caller.clone()
    }

    fn is_current(&self) -> bool {
        self.current.get()
    }
}

/// 手動で進める時計。tick 1 回で待機中の actor が 1 回分進む。
#[derive(Clone)]
struct Clock {
    inner: Rc<ClockInner>,
}

struct ClockInner {
    generation: Cell<u64>,
    wakers: RefCell<Vec<Waker>>,
}

impl Clock {
    fn new() -> Self {
        Self {
            inner: Rc::new(ClockInner {
                generation: Cell::new(0),
                wakers: RefCell::new(Vec::new()),
            }),
        }
    }

    fn wait(&self) -> BoxFuture<'static, ()> {
        let target = self.inner.generation.get() + 1;
        let inner = self.inner.clone();
        Box::pin(futures_util::future::poll_fn(move |cx| {
            if inner.generation.get() >= target {
                Poll::Ready(())
            } else {
                inner.wakers.borrow_mut().push(cx.waker().clone());
                Poll::Pending
            }
        }))
    }

    fn tick(&self) {
        self.inner.generation.set(self.inner.generation.get() + 1);
        for waker in self.inner.wakers.borrow_mut().drain(..) {
            waker.wake();
        }
    }
}

struct Harness {
    pool: Rc<RefCell<LocalPool>>,
    clock: Clock,
}

impl Harness {
    fn new() -> Self {
        Self {
            pool: Rc::new(RefCell::new(LocalPool::new())),
            clock: Clock::new(),
        }
    }

    fn driver(&self) -> WebChannelDriver {
        let spawner = Rc::new(RefCell::new(self.pool.borrow().spawner()));
        let clock = self.clock.clone();
        WebChannelDriver {
            spawn: Rc::new(move |future| {
                use futures_util::task::LocalSpawnExt;
                drop(spawner.borrow().spawn_local(future));
            }),
            wait: Rc::new(move |_millis| clock.wait()),
        }
    }

    fn channel(&self, wire: Rc<dyn WebTerminalWire>) -> WebTerminalChannel {
        WebTerminalChannel::new(WebChannelConfig {
            wire,
            driver: self.driver(),
            workspace_id: ApiWorkspaceId::try_new("workspace-1").unwrap(),
            display_root: PathBuf::from("/Snowfairy Host"),
            validate_sessions: |sessions| {
                if sessions.len() > 64 {
                    return Err("Terminal session 一覧が不正です".into());
                }
                Ok(())
            },
        })
    }

    /// spawn 済みの actor を全て停まるまで進める。
    fn run(&self) {
        self.pool.borrow_mut().run_until_stalled();
    }

    /// 時計を 1 回進めて actor を 1 歩進める。
    fn tick(&self) {
        self.clock.tick();
        self.pool.borrow_mut().run_until_stalled();
    }
}

fn attached_snapshot(id: &str, revision: u64, text: &str) -> TerminalSnapshot {
    let mut snapshot = TerminalSnapshot::empty(
        TerminalId::new(id),
        PathBuf::from("."),
        TerminalStatus::Running,
        TerminalSize::new(8, 2),
    );
    snapshot.revision = revision;
    snapshot.screen.rows[0].cells[0].text = text.to_owned();
    snapshot
}

fn delta_event(revision: u64, text: &str) -> TerminalEvent {
    let mut row = protocol_types::terminal::TerminalRow::empty(8);
    row.cells[0].text = text.to_owned();
    TerminalEvent::Delta(protocol_types::terminal::TerminalDelta {
        revision,
        size: TerminalSize::new(8, 2),
        changed_rows: vec![protocol_types::terminal::TerminalRowUpdate { row: 0, value: row }],
        cursor: Default::default(),
        modes: Default::default(),
        scrollback: None,
    })
}

/// 端末ごとに Host ID を割り当てる fake wire。
fn scripted_wire(host_ids: &[&str]) -> Rc<FakeWire> {
    let mut started: HashMap<String, u64> = HashMap::new();
    let host_ids: Vec<String> = host_ids.iter().map(|id| id.to_string()).collect();
    FakeWire::new(None, move |request| match request {
        TerminalRequest::StartProfile { .. } => {
            let host_id = host_ids
                .get(started.len())
                .cloned()
                .unwrap_or_else(|| "host-x".into());
            started.insert(host_id.clone(), 0);
            Ok(TerminalResponse::Started {
                id: TerminalId::new(host_id),
            })
        }
        TerminalRequest::Attach { id, .. } => Ok(TerminalResponse::Attached {
            snapshot: attached_snapshot(id.as_str(), 1, "attached"),
        }),
        _ => Ok(TerminalResponse::Completed),
    })
}

fn snapshot_event_text(events: &[TerminalEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            TerminalEvent::Snapshot(snapshot) => Some(snapshot.screen.plain_text()),
            _ => None,
        })
        .collect()
}

#[test]
fn pushed_events_reach_each_terminal_without_any_read_request() {
    let harness = Harness::new();
    let wire = scripted_wire(&["host-a", "host-b"]);
    let channel = harness.channel(wire.clone());
    let a = TerminalId::new("client-a");
    let b = TerminalId::new("client-b");
    channel
        .start(a.clone(), None, TerminalSize::new(8, 2), None)
        .unwrap();
    channel
        .start(b.clone(), None, TerminalSize::new(8, 2), None)
        .unwrap();
    let mut changes = channel.changes().unwrap();
    harness.run();
    // 開始時に各端末へ attach が 1 回ずつ送られている。
    assert_eq!(
        wire.count(|r| matches!(r, TerminalRequest::Attach { id, .. } if id.as_str() == "host-a")),
        1
    );
    assert_eq!(
        wire.count(|r| matches!(r, TerminalRequest::Attach { id, .. } if id.as_str() == "host-b")),
        1
    );

    channel.push("host-a", delta_event(2, "out-a"));
    channel.push("host-b", delta_event(2, "out-b"));
    let events_a = channel.drain(&a).unwrap();
    let events_again = channel.drain(&a).unwrap();
    let events_b = channel.drain(&b).unwrap();
    assert!(events_again.is_empty());
    // 端末ごとに独立した画面が届く。
    assert!(snapshot_event_text(&events_a).contains("out-a"));
    assert!(snapshot_event_text(&events_b).contains("out-b"));
    assert!(!snapshot_event_text(&events_a).contains("out-b"));
    // 変更通知が UI へ届く。
    assert!(changes.try_recv().is_ok());
    // 出力の取得に要求は使わない。時間が進んでも新しい要求は出ない。
    let before = wire.requests().len();
    harness.tick();
    assert_eq!(wire.requests().len(), before, "出力の取得要求は送らない");
}

#[test]
fn owner_change_from_wire_and_claim_reaches_ui() {
    let harness = Harness::new();
    let wire = FakeWire::new(Some("session-me"), move |request| match request {
        TerminalRequest::StartProfile { .. } => Ok(TerminalResponse::Started {
            id: TerminalId::new("host-1"),
        }),
        TerminalRequest::Attach { id, .. } => Ok(TerminalResponse::Attached {
            snapshot: attached_snapshot(id.as_str(), 1, "attached"),
        }),
        _ => Ok(TerminalResponse::Completed),
    });
    let channel = harness.channel(wire.clone());
    let id = TerminalId::new("client-1");
    channel
        .start(id.clone(), None, TerminalSize::new(8, 2), None)
        .unwrap();
    harness.run();
    channel.push(
        "host-1",
        TerminalEvent::Owner {
            owner: Some("other-session".into()),
        },
    );
    let events = channel.drain(&id).unwrap();
    assert!(events.iter().any(|event| matches!(
        event,
        TerminalEvent::Owner { owner: Some(owner) } if owner == "other-session"
    )));
    // claim は wire の claim になり、自分の caller id が owner として UI へ届く。
    channel.claim(&id).unwrap();
    harness.run();
    assert_eq!(
        wire.count(|r| matches!(r, TerminalRequest::Claim { .. })),
        1
    );
    let events = channel.drain(&id).unwrap();
    assert!(events.iter().any(|event| matches!(
        event,
        TerminalEvent::Owner { owner: Some(owner) } if owner == "session-me"
    )));
}

#[test]
fn delta_gap_reattaches_the_screen_instead_of_showing_a_broken_one() {
    let harness = Harness::new();
    let mut attaches = 0;
    let wire = FakeWire::new(None, move |request| match request {
        TerminalRequest::Attach { id, .. } => {
            attaches += 1;
            let mut snapshot = attached_snapshot(id.as_str(), 1, "attached");
            snapshot.revision = if attaches == 1 { 1 } else { 3 };
            Ok(TerminalResponse::Attached { snapshot })
        }
        _ => Ok(TerminalResponse::Completed),
    });
    let channel = harness.channel(wire.clone());
    let id = TerminalId::new("host-1");
    channel.attach(&id, None, TerminalSize::new(8, 2)).unwrap();
    harness.run();
    let _ = channel.drain(&id).unwrap();
    // revision 2 が欠けた差分は適用せず、attach で取り直す。
    channel.push("host-1", delta_event(3, "skipped"));
    let events = channel.drain(&id).unwrap();
    assert!(!snapshot_event_text(&events).contains("skipped"));
    harness.run();
    assert_eq!(
        wire.count(|r| matches!(r, TerminalRequest::Attach { .. })),
        2,
        "差分の欠落は attach で修復する"
    );
    // 取り直した版から差分を重ねられる。
    channel.push("host-1", delta_event(4, "resumed"));
    let events = channel.drain(&id).unwrap();
    assert!(snapshot_event_text(&events).contains("resumed"));
}

#[test]
fn stale_connection_stops_actors_without_failing_terminals() {
    let harness = Harness::new();
    let wire = scripted_wire(&["host-1"]);
    let channel = harness.channel(wire.clone());
    let id = TerminalId::new("client-1");
    channel
        .start(id.clone(), None, TerminalSize::new(8, 2), None)
        .unwrap();
    harness.run();
    wire.set_current(false);
    // 次の操作で接続が無効だと分かった actor は静かに終了し、失敗イベントは積まない。
    channel.claim(&id).unwrap();
    harness.run();
    let events = channel.drain(&id).unwrap();
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, TerminalEvent::Failed(_)))
    );
    assert_eq!(
        wire.count(|r| matches!(r, TerminalRequest::Claim { .. })),
        0,
        "切断済みの接続へ要求を送らない"
    );
}

#[test]
fn discovery_publishes_profiles_and_sessions_under_display_root() {
    let harness = Harness::new();
    let wire = FakeWire::new(None, |request| match request {
        TerminalRequest::Profiles { .. } => Ok(TerminalResponse::Profiles {
            profiles: TerminalProfiles::new(
                vec![TerminalProfile::new("shell", "Shell", "/bin/sh")],
                Some(TerminalProfileId::new("shell")),
            ),
        }),
        TerminalRequest::List { .. } => Ok(TerminalResponse::Sessions {
            sessions: vec![attached_snapshot("host-x", 0, "")],
        }),
        _ => Ok(TerminalResponse::Completed),
    });
    let channel = harness.channel(wire.clone());
    channel.start_discovery();
    harness.run();
    assert_eq!(
        channel.profiles().map(|profiles| profiles.profiles.len()),
        Some(1)
    );
    let discovered = channel.discovered();
    assert_eq!(discovered.len(), 1);
    assert_eq!(discovered[0].id.as_str(), "host-x");
    assert_eq!(discovered[0].cwd, PathBuf::from("/Snowfairy Host"));
    assert_eq!(
        wire.count(|r| matches!(r, TerminalRequest::Profiles { .. })),
        1
    );
    assert_eq!(wire.count(|r| matches!(r, TerminalRequest::List { .. })), 1);
}
