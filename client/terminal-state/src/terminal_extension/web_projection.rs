//! Web の Terminal UI に渡す表示状態とイベント。

use protocol_types::terminal::{TerminalEvent, TerminalRevision, TerminalSnapshot, TerminalStatus};

/// wire の出力イベントを受け取り、UI へ渡す最新の snapshot とイベントを保持する。
///
/// 画面モデルはこの構造体だけが持つ。非表示タブでも出力は続くため、
/// 未送信の Snapshot/Owner イベントは最新 1 件だけを保持する。
pub struct Projection {
    pub snapshot: TerminalSnapshot,
    /// wire の読み取り位置。差分の連続性検査だけに使う。
    wire_revision: TerminalRevision,
    owner: Option<String>,
    pub events: Vec<TerminalEvent>,
    pub finished: bool,
}

/// `apply_events` の結果。
pub struct EventApply {
    /// 差分が連続して適用できたか。`false` なら呼び出し元が attach で取り直す。
    pub contiguous: bool,
    /// UI へ積むイベントがあったか。
    pub changed: bool,
}

impl Projection {
    pub fn new(snapshot: TerminalSnapshot) -> Self {
        Self {
            wire_revision: snapshot.revision,
            snapshot,
            owner: None,
            events: Vec::new(),
            finished: false,
        }
    }

    /// wire の出力イベントを画面へ適用する。
    ///
    /// 差分の適用に失敗した場合は `Err` を返す。それ以前のイベントは画面へ
    /// 反映済みで、呼び出し元は terminal を失敗として閉じる。
    pub fn apply_events(&mut self, events: Vec<TerminalEvent>) -> Result<EventApply, String> {
        let mut contiguous = true;
        let mut changed = false;
        let before = self.snapshot.screen.clone();
        for event in events {
            match event {
                TerminalEvent::Delta(delta) => {
                    if self.finished {
                        continue;
                    }
                    if delta.revision == self.wire_revision + 1 {
                        self.snapshot
                            .screen
                            .apply_delta(&delta)
                            .map_err(|error| error.to_string())?;
                        self.wire_revision = delta.revision;
                    } else if delta.revision > self.wire_revision {
                        contiguous = false;
                    }
                }
                TerminalEvent::Snapshot(snapshot) => {
                    if self.finished {
                        continue;
                    }
                    if snapshot.revision >= self.wire_revision {
                        self.snapshot.screen = snapshot.screen;
                        self.wire_revision = snapshot.revision;
                        contiguous = true;
                    }
                }
                TerminalEvent::Owner { owner } => {
                    if self.set_owner(owner) {
                        changed = true;
                    }
                }
                TerminalEvent::Exited { code } => {
                    if !self.finished {
                        self.finish_exit(code);
                        changed = true;
                    }
                }
                TerminalEvent::Failed(error) => {
                    if !self.finished {
                        self.fail(error);
                        changed = true;
                    }
                }
            }
        }
        if !self.finished && self.snapshot.screen != before {
            self.push_screen();
            changed = true;
        }
        Ok(EventApply {
            contiguous,
            changed,
        })
    }

    /// attach で取り直した snapshot の画面を反映する。古いものは捨てる。
    ///
    /// 戻り値は画面が変わったかどうか。
    pub fn reset(&mut self, snapshot: TerminalSnapshot) -> bool {
        if self.finished || snapshot.revision < self.wire_revision {
            return false;
        }
        let changed = snapshot.screen != self.snapshot.screen;
        self.snapshot.screen = snapshot.screen;
        self.wire_revision = snapshot.revision;
        if changed {
            self.push_screen();
        }
        changed
    }

    /// 操作権の変化を UI のイベントへ積む。変わったら `true`。
    pub fn set_owner(&mut self, owner: Option<String>) -> bool {
        if self.finished || self.owner == owner {
            return false;
        }
        self.owner = owner.clone();
        self.events
            .retain(|event| !matches!(event, TerminalEvent::Owner { .. }));
        self.events.push(TerminalEvent::Owner { owner });
        true
    }

    pub fn fail(&mut self, error: String) {
        if !self.finished {
            self.finished = true;
            self.snapshot.status = TerminalStatus::Failed;
            self.events.push(TerminalEvent::Failed(error));
        }
    }

    fn finish_exit(&mut self, code: Option<i32>) {
        self.finished = true;
        self.snapshot.status = TerminalStatus::Exited;
        self.events.push(TerminalEvent::Exited { code });
    }

    /// 変更後の画面を最新 snapshot 1 件だけ UI へ積む。
    fn push_screen(&mut self) {
        self.snapshot.revision += 1;
        self.events
            .retain(|event| !matches!(event, TerminalEvent::Snapshot(_)));
        self.events
            .push(TerminalEvent::Snapshot(self.snapshot.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol_types::terminal::{TerminalDelta, TerminalId, TerminalSize};

    fn snapshot(id: &str) -> TerminalSnapshot {
        TerminalSnapshot::empty(
            TerminalId::new(id),
            ".".into(),
            TerminalStatus::Running,
            TerminalSize::new(8, 2),
        )
    }

    fn delta(revision: u64, text: &str) -> TerminalEvent {
        let mut row = protocol_types::terminal::TerminalRow::empty(8);
        row.cells[0].text = text.to_owned();
        TerminalEvent::Delta(TerminalDelta {
            revision,
            size: TerminalSize::new(8, 2),
            changed_rows: vec![protocol_types::terminal::TerminalRowUpdate { row: 0, value: row }],
            cursor: Default::default(),
            modes: Default::default(),
            scrollback: None,
        })
    }

    #[test]
    fn delivers_changed_screen_owner_and_exit_in_order() {
        let mut state = Projection::new(snapshot("client-id"));
        let applied = state.apply_events(Vec::new()).unwrap();
        assert!(!applied.changed && applied.contiguous);
        let applied = state
            .apply_events(vec![
                delta(1, "x"),
                TerminalEvent::Owner {
                    owner: Some("owner".into()),
                },
            ])
            .unwrap();
        assert!(applied.changed && applied.contiguous);
        assert!(state.events.iter().any(
            |event| matches!(event, TerminalEvent::Snapshot(snapshot) if snapshot.revision == 1)
        ));
        assert!(state.events.iter().any(|event| matches!(
            event,
            TerminalEvent::Owner { owner: Some(owner) } if owner == "owner"
        )));
        let applied = state
            .apply_events(vec![
                delta(2, "x"),
                TerminalEvent::Owner {
                    owner: Some("owner".into()),
                },
            ])
            .unwrap();
        assert!(!applied.changed, "画面も owner も変わらなければ通知しない");
        let applied = state
            .apply_events(vec![TerminalEvent::Exited { code: Some(0) }])
            .unwrap();
        assert!(applied.changed);
        assert_eq!(state.snapshot.status, TerminalStatus::Exited);
        // 終了後は画面も owner も更新しない。
        let applied = state
            .apply_events(vec![
                delta(3, "y"),
                TerminalEvent::Owner {
                    owner: Some("late".into()),
                },
            ])
            .unwrap();
        assert!(!applied.changed);
        state.fail("late".into());
        assert_eq!(state.events.len(), 3);
    }

    #[test]
    fn detects_delta_gap_and_resyncs_with_reset() {
        let mut state = Projection::new(snapshot("id"));
        let applied = state
            .apply_events(vec![delta(1, "a"), delta(3, "c")])
            .unwrap();
        assert!(!applied.contiguous, "revision 2 が抜けている");
        assert!(state.snapshot.screen.plain_text().contains('a'));
        assert!(!state.snapshot.screen.plain_text().contains('c'));
        let mut resync = snapshot("id");
        resync.revision = 3;
        resync.screen.rows[0].cells[0].text = "c".into();
        assert!(state.reset(resync));
        assert!(state.snapshot.screen.plain_text().contains('c'));
        // 古い snapshot は捨てる。
        let mut older = snapshot("id");
        older.revision = 2;
        assert!(!state.reset(older));
    }

    #[test]
    fn stalled_view_keeps_only_latest_snapshot_and_owner() {
        let mut state = Projection::new(snapshot("id"));
        for value in 0..1000 {
            state
                .apply_events(vec![
                    delta(value + 1, &value.to_string()),
                    TerminalEvent::Owner {
                        owner: Some(value.to_string()),
                    },
                ])
                .unwrap();
        }
        assert_eq!(state.events.len(), 2);
        assert_eq!(state.snapshot.revision, 1000);
        assert!(state.events.iter().any(|event| matches!(
            event,
            TerminalEvent::Owner { owner: Some(owner) } if owner == "999"
        )));
    }
}
