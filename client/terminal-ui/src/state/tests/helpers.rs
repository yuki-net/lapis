use super::*;
use protocol_types::terminal::TerminalId;
use protocol_types::terminal::{
    TerminalBackend, TerminalDelta, TerminalEvent, TerminalInput, TerminalRow, TerminalRowUpdate,
    TerminalSize, TerminalStatus,
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

pub(super) fn model_row(columns: u16, text: &str) -> TerminalRow {
    let mut row = TerminalRow::empty(columns);
    for (column, character) in text.chars().take(columns as usize).enumerate() {
        row.cells[column].text = character.to_string();
    }
    row
}

pub(super) fn model_delta(revision: u64, size: TerminalSize, text: &str) -> TerminalDelta {
    TerminalDelta {
        revision,
        size,
        changed_rows: vec![TerminalRowUpdate {
            row: 0,
            value: model_row(size.columns, text),
        }],
        cursor: Default::default(),
        modes: Default::default(),
        scrollback: None,
    }
}

pub(super) struct Backend {
    pub(super) next: AtomicUsize,
    pub(super) terminated: AtomicUsize,
    pub(super) events: Mutex<HashMap<String, Vec<TerminalEvent>>>,
    pub(super) inputs: Mutex<Vec<TerminalId>>,
    pub(super) sent_inputs: Mutex<Vec<TerminalInput>>,
    pub(super) input_calls: AtomicUsize,
    /// 0 始まりの input 呼び出し番号。一度だけ失敗させる。
    pub(super) fail_input_calls: Mutex<Vec<usize>>,
    pub(super) drains: AtomicUsize,
    pub(super) fail_drain_for: Mutex<Option<String>>,
    /// 起動時に要求された profile。自動起動と例外操作の検証に使う。
    pub(super) started_profiles: Mutex<Vec<Option<protocol_types::terminal::TerminalProfileId>>>,
    /// 起動時に要求された列数・行数。初回起動サイズの検証に使う。
    pub(super) started_sizes: Mutex<Vec<(u16, u16)>>,
    /// 再アタッチの回数。起動直後の二重 attach を検証する。
    pub(super) attach_calls: AtomicUsize,
    /// attach を成功させるか。既定は失敗し、起動時のフォールバックを通す。
    pub(super) attach_succeeds: std::sync::atomic::AtomicBool,
    /// Host が公開する profile 一覧。
    pub(super) profiles: Mutex<protocol_types::terminal::TerminalProfiles>,
    pub(super) fail_profiles: std::sync::atomic::AtomicBool,
    /// この backend を使う Client 自身の caller id。
    pub(super) caller: String,
    /// claim の記録。take over ボタンの検証に使う。
    pub(super) claims: Mutex<Vec<TerminalId>>,
    /// claim を失敗させるか。
    pub(super) fail_claim: std::sync::atomic::AtomicBool,
}

impl Default for Backend {
    fn default() -> Self {
        Self {
            next: AtomicUsize::new(0),
            terminated: AtomicUsize::new(0),
            events: Mutex::new(HashMap::new()),
            inputs: Mutex::new(Vec::new()),
            sent_inputs: Mutex::new(Vec::new()),
            input_calls: AtomicUsize::new(0),
            fail_input_calls: Mutex::new(Vec::new()),
            drains: AtomicUsize::new(0),
            fail_drain_for: Mutex::new(None),
            started_profiles: Mutex::new(Vec::new()),
            started_sizes: Mutex::new(Vec::new()),
            attach_calls: AtomicUsize::new(0),
            attach_succeeds: std::sync::atomic::AtomicBool::new(false),
            profiles: Mutex::new(protocol_types::terminal::TerminalProfiles::default()),
            fail_profiles: std::sync::atomic::AtomicBool::new(false),
            caller: "test-client".to_owned(),
            claims: Mutex::new(Vec::new()),
            fail_claim: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

impl TerminalBackend for Backend {
    fn start(&self, cwd: &Path, columns: u16, rows: u16) -> Result<TerminalId, TerminalError> {
        self.start_profile(cwd, columns, rows, None)
    }
    fn start_profile(
        &self,
        _: &Path,
        columns: u16,
        rows: u16,
        profile: Option<&protocol_types::terminal::TerminalProfileId>,
    ) -> Result<TerminalId, TerminalError> {
        self.started_profiles.lock().unwrap().push(profile.cloned());
        self.started_sizes.lock().unwrap().push((columns, rows));
        Ok(TerminalId::new(format!(
            "terminal-{}",
            self.next.fetch_add(1, Ordering::Relaxed)
        )))
    }
    fn attach(
        &self,
        cwd: &Path,
        id: &TerminalId,
    ) -> Result<protocol_types::terminal::TerminalSnapshot, TerminalError> {
        self.attach_calls.fetch_add(1, Ordering::Relaxed);
        if !self.attach_succeeds.load(Ordering::Relaxed) {
            return Err(TerminalError::new("attach unavailable"));
        }
        let (columns, rows) = self
            .started_sizes
            .lock()
            .unwrap()
            .last()
            .copied()
            .unwrap_or((80, 24));
        Ok(protocol_types::terminal::TerminalSnapshot::empty(
            id.clone(),
            cwd.to_owned(),
            TerminalStatus::Running,
            TerminalSize::new(columns, rows),
        ))
    }
    fn profiles(
        &self,
        _: &Path,
    ) -> Result<protocol_types::terminal::TerminalProfiles, TerminalError> {
        if self.fail_profiles.load(Ordering::Relaxed) {
            return Err(TerminalError::new("profiles unavailable"));
        }
        Ok(self.profiles.lock().unwrap().clone())
    }
    fn input(&self, id: &TerminalId, input: &TerminalInput) -> Result<(), TerminalError> {
        self.inputs.lock().unwrap().push(id.clone());
        let call = self.input_calls.fetch_add(1, Ordering::Relaxed);
        let failed = {
            let mut failures = self.fail_input_calls.lock().unwrap();
            failures
                .iter()
                .position(|index| *index == call)
                .map(|position| failures.remove(position))
                .is_some()
        };
        if failed {
            return Err(TerminalError::new("input failed"));
        }
        self.sent_inputs.lock().unwrap().push(input.clone());
        Ok(())
    }
    fn resize(&self, _: &TerminalId, _: u16, _: u16) -> Result<(), TerminalError> {
        Ok(())
    }
    fn drain(&self, id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError> {
        self.drains.fetch_add(1, Ordering::Relaxed);
        if self.fail_drain_for.lock().unwrap().as_deref() == Some(id.as_str()) {
            return Err(TerminalError::new("drain failed"));
        }
        Ok(self
            .events
            .lock()
            .unwrap()
            .remove(id.as_str())
            .unwrap_or_default())
    }
    fn terminate(&self, _: &TerminalId) -> Result<(), TerminalError> {
        self.terminated.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    fn caller_id(&self) -> Option<String> {
        Some(self.caller.clone())
    }
    fn claim(&self, id: &TerminalId) -> Result<(), TerminalError> {
        self.claims.lock().unwrap().push(id.clone());
        if self.fail_claim.load(Ordering::Relaxed) {
            return Err(TerminalError::new("claim failed"));
        }
        // claim が通ると Host は自分の caller id を owner として通知する。
        self.events
            .lock()
            .unwrap()
            .entry(id.as_str().to_owned())
            .or_default()
            .push(TerminalEvent::Owner {
                owner: Some(self.caller.clone()),
            });
        Ok(())
    }
}

pub(super) fn feature() -> (TerminalSessions, Arc<Backend>) {
    let backend = Arc::new(Backend::default());
    (
        TerminalSessions::new(
            TerminalSession::new(backend.clone()),
            Some("workspace".into()),
            ConversationId::new("first"),
        ),
        backend,
    )
}

/// UI 側の状態が条件を満たすまで worker の応答を待つ。
pub(super) fn settle_ui(
    cx: &mut gpui::TestAppContext,
    mut done: impl FnMut(&mut gpui::TestAppContext) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        if done(cx) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "terminal ui did not settle"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.run_until_parked();
        std::thread::yield_now();
    }
}

pub(super) fn drain_inputs(
    cx: &mut gpui::TestAppContext,
    feature: &gpui::Entity<TerminalFeature>,
    done: impl Fn(&TerminalFeature) -> bool,
) {
    settle_ui(cx, |cx| cx.update(|cx| done(feature.read(cx))));
}
