use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use client_terminal_state::{RestoredTerminal, TerminalSession};
use protocol_types::editor_core::ConversationId;
use protocol_types::terminal::TerminalError;
#[cfg(test)]
use protocol_types::terminal::TerminalStatus;

/// 変更通知 1 回分の投影結果。
///
/// 変化がないときに snapshot を複製しないため、投影の要否を型で表す。
pub(super) enum DrainProjection {
    /// 画面にも操作権にも変化がない。UI は投影も再描画もしない。
    Unchanged,
    /// 変化した、または取得に失敗した。現在の投影へ適用する。
    Changed {
        version: u64,
        terminals: Vec<protocol_types::terminal::TerminalSnapshot>,
        owners: HashMap<String, Option<String>>,
        /// 取得中の失敗。現在の投影に重ねて message だけを更新する。
        error: Option<String>,
    },
}

pub(super) struct TerminalSessions {
    pub session: TerminalSession,
    active_context: (Option<PathBuf>, ConversationId),
    inactive_sessions: HashMap<(Option<PathBuf>, ConversationId), TerminalSession>,
    /// 画面の投影順を決める単調増加の版。worker 上で観測した順序を表す。
    version: u64,
    pub(super) live_sessions: Arc<AtomicBool>,
    /// 投影 payload を作った回数。変化のない取り込みが複製しないことを検証する。
    #[cfg(test)]
    pub(super) payloads: usize,
}

impl TerminalSessions {
    pub fn new(
        session: TerminalSession,
        root: Option<PathBuf>,
        conversation: ConversationId,
    ) -> Self {
        let live_sessions = Arc::new(AtomicBool::new(session.terminals().iter().any(
            |terminal| {
                matches!(
                    terminal.status,
                    protocol_types::terminal::TerminalStatus::Running
                        | protocol_types::terminal::TerminalStatus::Disconnected
                )
            },
        )));
        Self {
            session,
            active_context: (root, conversation),
            inactive_sessions: HashMap::new(),
            version: 0,
            live_sessions,
            #[cfg(test)]
            payloads: 0,
        }
    }

    /// 最後に観測した画面の版。UI はより新しい版だけを適用する。
    pub fn version(&self) -> u64 {
        self.version
    }

    /// 各 Terminal の操作権。owner だけが入力できる。
    pub fn owners(&self) -> &std::collections::HashMap<String, Option<String>> {
        self.session.owners()
    }

    fn bump(&mut self) {
        let live = std::iter::once(&self.session)
            .chain(self.inactive_sessions.values())
            .flat_map(TerminalSession::terminals)
            .any(|terminal| {
                matches!(
                    terminal.status,
                    protocol_types::terminal::TerminalStatus::Running
                        | protocol_types::terminal::TerminalStatus::Disconnected
                )
            });
        self.live_sessions.store(live, Ordering::Release);
        self.version = self.version.wrapping_add(1);
    }

    pub fn switch_context(
        &mut self,
        root: Option<PathBuf>,
        conversation: ConversationId,
        summaries: &[RestoredTerminal],
    ) -> Vec<protocol_types::terminal::TerminalSnapshot> {
        let context = (root, conversation);
        if self.active_context == context {
            return self.session.terminals().to_vec();
        }
        let next = self.inactive_sessions.remove(&context).unwrap_or_else(|| {
            let mut session = TerminalSession::new(self.session.backend());
            if context.0.is_some() {
                session.restore_summaries(summaries);
            }
            session
        });
        let previous = std::mem::replace(&mut self.session, next);
        let previous_context = std::mem::replace(&mut self.active_context, context);
        self.inactive_sessions.insert(previous_context, previous);
        self.bump();
        self.session.terminals().to_vec()
    }

    /// push された状態変化を全 Session から取り込む。
    pub fn drain(&mut self) -> Result<bool, TerminalError> {
        let mut changed = false;
        let mut first_error = None;
        for session in std::iter::once(&mut self.session).chain(self.inactive_sessions.values_mut())
        {
            match session.drain() {
                Ok(updated) => changed |= updated,
                Err(error) if first_error.is_none() => first_error = Some(error),
                Err(_) => {}
            }
        }
        if changed || first_error.is_some() {
            self.bump();
        }
        first_error.map_or(Ok(changed), Err)
    }

    /// 変更通知 1 回分の確認。
    ///
    /// 変化がなければ snapshot を複製しない。`drain` が `Ok(true)` を返したか
    /// 失敗したときだけ、投影用の一覧と操作権を作る。
    pub fn drain_projection(&mut self) -> DrainProjection {
        match self.drain() {
            Ok(false) => DrainProjection::Unchanged,
            Ok(true) => self.projection(None),
            Err(error) => self.projection(Some(error.to_string())),
        }
    }

    fn projection(&mut self, error: Option<String>) -> DrainProjection {
        #[cfg(test)]
        {
            self.payloads += 1;
        }
        DrainProjection::Changed {
            version: self.version(),
            terminals: self.session.terminals().to_vec(),
            owners: self.owners().clone(),
            error,
        }
    }

    /// この実体が所有する全 Session を終了する。
    ///
    /// タブごとに独立した TerminalFeature を持つため、ここで止まるのは
    /// このタブのセッションだけ。他のタブの PTY には触れない。
    /// 退避中のコンテキストも同じタブの所有物なので併せて止める。
    pub fn close_all(
        &mut self,
    ) -> (
        Result<(), String>,
        Vec<protocol_types::terminal::TerminalSnapshot>,
    ) {
        let mut failure = None;
        for session in std::iter::once(&mut self.session).chain(self.inactive_sessions.values_mut())
        {
            let ids = session
                .terminals()
                .iter()
                .map(|terminal| terminal.id.clone())
                .collect::<Vec<_>>();
            for id in ids {
                if let Err(error) = session.terminate_and_forget(&id)
                    && failure.is_none()
                {
                    failure = Some(error.to_string());
                }
            }
        }
        self.bump();
        (
            failure.map_or(Ok(()), Err),
            self.session.terminals().to_vec(),
        )
    }

    pub(super) fn action(
        &mut self,
        operation: impl FnOnce(&mut TerminalSession) -> Result<(), TerminalError>,
    ) -> (
        Result<(), String>,
        Vec<protocol_types::terminal::TerminalSnapshot>,
    ) {
        let result = operation(&mut self.session).map_err(|error| error.to_string());
        self.bump();
        (result, self.session.terminals().to_vec())
    }

    #[cfg(test)]
    pub fn has_running_process(&self) -> bool {
        std::iter::once(&self.session)
            .chain(self.inactive_sessions.values())
            .flat_map(TerminalSession::terminals)
            .any(|terminal| terminal.status == TerminalStatus::Running)
    }
}
