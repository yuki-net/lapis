#[derive(Default)]
pub(super) struct TerminalRequests {
    pub(super) gate: client_runtime::client_adapter::ResponseGate,
    drain_gate: client_runtime::client_adapter::ResponseGate,
    drain_pending: bool,
    pub(super) pending_actions: usize,
    pub(super) context_unavailable: bool,
}

/// ターミナルタブを開いたときの自動起動の進み具合。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum AutoStart {
    /// まだ開始していない。タブが見えていれば開始してよい。
    #[default]
    Idle,
    /// 起動を試行済み。タブを閉じるかコンテキストが変わるまで再試行しない。
    Finished,
}

impl TerminalRequests {
    pub(super) fn begin_action(&mut self) -> client_runtime::client_worker::RequestToken {
        self.pending_actions += 1;
        self.gate.issue()
    }

    pub(super) fn finish_action(
        &mut self,
        token: client_runtime::client_worker::RequestToken,
    ) -> bool {
        self.pending_actions = self.pending_actions.saturating_sub(1);
        self.gate.accept(token)
    }

    pub(super) fn begin_drain(&mut self) -> Option<client_runtime::client_worker::RequestToken> {
        // 取り込みは応答を伴わないので、進行中の action が妨げにならない。
        // 専用の gate を使い、action の結果を上書きしない。
        if self.context_unavailable || self.drain_pending {
            return None;
        }
        self.drain_pending = true;
        Some(self.drain_gate.issue())
    }

    pub(super) fn finish_drain(
        &mut self,
        token: client_runtime::client_worker::RequestToken,
    ) -> bool {
        // 古い通知で新しい取り込みの pending を解除しない。
        if !self.drain_gate.accept(token) {
            return false;
        }
        self.drain_pending = false;
        true
    }

    /// context の切替などで、進行中の action と取り込みの両方を破棄する。
    pub(super) fn invalidate(&mut self) {
        self.gate.invalidate();
        self.drain_gate.invalidate();
        self.drain_pending = false;
    }
}
