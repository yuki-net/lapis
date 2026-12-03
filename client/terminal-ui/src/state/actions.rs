use super::*;

impl TerminalFeature {
    pub fn set_context(
        &mut self,
        root: Option<std::path::PathBuf>,
        conversation: ConversationId,
        summaries: Vec<RestoredTerminal>,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self.requests.context_unavailable
            && self.conversation == conversation
            && self.root == root
        {
            return;
        }
        let next = conversation.clone();
        let next_root = root.clone();
        self.requests.invalidate();
        let token = self.requests.begin_action();
        let admitted = self.worker.submit(
            cx,
            move |sessions| {
                let terminals = sessions.switch_context(next_root, next, &summaries);
                Ok((sessions.version(), terminals, sessions.owners().clone()))
            },
            move |feature, result, cx| {
                if !feature.requests.finish_action(token) {
                    return;
                }
                match result {
                    Ok((version, terminals, owners)) => {
                        feature.apply_projection(version, terminals, owners);
                    }
                    Err(error) => {
                        feature.requests.context_unavailable = true;
                        feature.root = None;
                        feature.terminals.clear();
                        feature.message = error;
                        feature.message_from_poll = false;
                    }
                }
                cx.notify();
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.requests.context_unavailable = true;
            self.root = None;
            self.terminals.clear();
            self.message = error;
            self.message_from_poll = false;
            cx.notify();
            return;
        }
        self.requests.context_unavailable = false;
        if let Some(selected) = self.active_id() {
            self.selected_by_context
                .insert((self.root.clone(), self.conversation.clone()), selected);
        }
        self.selected = self
            .selected_by_context
            .get(&(root.clone(), conversation.clone()))
            .cloned();
        self.discovered.clear();
        self.marked.clear();
        // 送信先の session が変わるため、未送信入力は引き継がない。
        self.inputs.clear();
        self.input_flush_scheduled = false;
        self.input_recovery = false;
        self.resyncing_inputs = false;
        // 進行中の再同期の結果を、切り替え後の状態へ適用しない。
        self.input_epoch = self.input_epoch.wrapping_add(1);
        let input_error = self.input_error.take();
        if input_error.is_some_and(|(_, error)| error == self.message) {
            self.message.clear();
        }
        self.root = root;
        self.conversation = conversation;
        self.terminals.clear();
        // コンテキストが変われば、次にタブが現れたとき改めて自動起動する。
        // タブが見えたままなら、profile 取得後に改めて 1 回だけ起動する。
        self.auto_start = AutoStart::Idle;
        self.pending_auto_start = self.tab_visible;
        self.load_profiles(cx);
        // 固定参照を持つタブは、切り替え先のコンテキストで同じ PTY へ戻す。
        // 戻さないと表示だけが空のまま残る。
        if let Some(resource) = self.bound_resource.clone() {
            self.attach(resource, cx);
        }
        cx.notify();
    }
    /// 新しいシェルは新しいタブとして開く。タブは1セッションだけを持つ。
    pub(crate) fn request_new_tab(&mut self, cx: &mut gpui::Context<Self>) {
        cx.emit(TerminalFeatureEvent::NewTabRequested);
    }

    /// Host の変更通知を受けたときに、この実体の表示を更新する。
    /// Shell が1本の通知を全タブへ配るため、複数タブでも購読は1回で済む。
    ///
    /// 通知は出力の発見経路なので 100ms 間隔のまま受け取る。非表示タブでは
    /// poll だけを間引き、表示に戻ったとき `sync_tab_presence` が追いつく。
    pub(crate) fn note_change(&mut self, cx: &mut gpui::Context<Self>) {
        if self.profiles_retry {
            self.profiles_retry = false;
            self.load_profiles(cx);
        }
        if self.hidden_poll.admit(self.tab_visible) {
            self.poll(cx);
        }
    }

    /// ターミナルタブが見えているかを Feature へ伝える。見えたら既定 profile で1回だけ自動起動する。
    ///
    /// パネルや Zone を閉じただけ、または他 Task の表示へ切り替えただけでは
    /// セッションを終了しない（Workspace の detach と同じ扱い）。
    /// 終了はタブを閉じる操作 `close_session` だけが行う。
    pub(crate) fn sync_tab_presence(&mut self, visible: bool, cx: &mut gpui::Context<Self>) {
        let became_visible = visible && !self.tab_visible;
        self.tab_visible = visible;
        self.pending_auto_start = visible;
        // 表示中は、コンテキスト切替などで未起動に戻ったときも1回だけ起動を試みる。
        // 表示領域のサイズが未確定なら、初回描画後の次フレームに任せる。
        if visible {
            // 非表示中に間引いていた通知を数え直し、次の通知は必ず poll する。
            self.hidden_poll.reset();
            self.ensure_auto_start(cx);
            if became_visible {
                // 非表示中の出力へ、表示に戻った時点で一度に追いつく。
                // 通知は Terminal が動いている間しか来ないため、終了直後に
                // 表示へ戻しても最後の画面を残さないよう、ここで確認する。
                self.poll(cx);
            }
        }
    }

    /// profile とコンテキストが揃った時点で、保留中の自動起動を1回だけ実行する。
    ///
    /// 表示領域のサイズが分かるまでは起動しない。初回描画で `pending_size` が
    /// 決まり、次のフレームでここが呼ばれる。
    pub(crate) fn ensure_auto_start(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.pending_auto_start
            || !self.profiles_loaded
            || self.root.is_none()
            || self.pending_size.is_none()
        {
            return;
        }
        self.pending_auto_start = false;
        if self.auto_start != AutoStart::Idle {
            return;
        }
        if self.bound_resource.is_some() {
            // 既存の Host Terminal を参照するタブ。再アタッチに任せ、新しい shell は起動しない。
            self.auto_start = AutoStart::Finished;
            return;
        }
        if !self.terminals.is_empty() {
            // 復元した既存セッションがある。新しく shell は起動しない。
            self.auto_start = AutoStart::Finished;
            return;
        }
        self.auto_start = AutoStart::Finished;
        let profile = self.resolved_default_profile();
        self.start_profile(profile, cx);
    }

    /// ターミナルタブを閉じたときの終了。表示中のコンテキストの Session を止める。
    pub(crate) fn close_session(&mut self, cx: &mut gpui::Context<Self>) {
        // 閉じた直後に開き直しても、次の表示で自動起動できるようにする。
        self.auto_start = AutoStart::Idle;
        self.pending_auto_start = false;
        self.tab_visible = false;
        self.requests.invalidate();
        if self.root.is_none() {
            self.reset_after_close();
            cx.notify();
            return;
        }
        let token = self.requests.begin_action();
        let admitted = self.worker.submit(
            cx,
            |sessions| {
                let (outcome, terminals) = sessions.close_all();
                Ok((
                    outcome,
                    sessions.version(),
                    terminals,
                    sessions.owners().clone(),
                ))
            },
            move |feature, result, cx| {
                if !feature.requests.finish_action(token) {
                    return;
                }
                match result {
                    Ok((outcome, version, terminals, owners)) => {
                        feature.apply_projection(version, terminals, owners);
                        feature.message = outcome.err().unwrap_or_default();
                    }
                    Err(error) => feature.message = error,
                }
                feature.message_from_poll = false;
                // 閉じる応答より前にタブを開き直した場合も、表示中のタブを空のまま残さない。
                // reset_after_close は固定参照も消すため、Terminal が残っていなければ
                // 改めて既定 profile の自動起動を行う。
                feature.reset_after_close();
                feature.pending_auto_start = feature.tab_visible;
                feature.load_profiles(cx);
                cx.notify();
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.message = error;
            self.message_from_poll = false;
            self.reset_after_close();
            cx.notify();
        }
    }

    pub(crate) fn requires_close_confirmation(&self) -> bool {
        self.live_sessions.load(Ordering::Acquire)
            || self.requests.pending_actions > 0
            || self.requests.context_unavailable
            || (self.pending_auto_start && self.root.is_some())
            || (self.bound_resource.is_some() && self.terminals.is_empty())
            || self.terminals.iter().any(|terminal| {
                matches!(
                    terminal.status,
                    protocol_types::terminal::TerminalStatus::Running
                        | protocol_types::terminal::TerminalStatus::Disconnected
                )
            })
    }

    /// 設定で選ばれた既定 profile。Host が公開していない ID は Host 既定へ倒す。
    pub(crate) fn resolved_default_profile(
        &self,
    ) -> Option<protocol_types::terminal::TerminalProfileId> {
        let id = self.default_profile.clone()?;
        self.profiles.find(&id).map(|_| id)
    }

    /// 閉じたタブの表示状態を捨て、次に開いたとき自動起動できるようにする。
    pub(super) fn reset_after_close(&mut self) {
        self.selected = None;
        self.bound_resource = None;
        self.selected_by_context.clear();
        self.discovered.clear();
        self.inputs.clear();
        self.input_flush_scheduled = false;
        self.resyncing_inputs = false;
        self.input_error = None;
        self.visible_output = None;
        self.last_size = None;
        self.auto_start = AutoStart::Idle;
    }

    pub(crate) fn start_profile(
        &mut self,
        profile: Option<protocol_types::terminal::TerminalProfileId>,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        // 表示領域のサイズが分かっていれば、そのサイズで PTY を作る。
        // 初回描画より前に起動する headless な経路だけ既定値へ倒す。
        let size = self.pending_size.unwrap_or((120, 30));
        let token = self.requests.begin_action();
        let admitted = self.worker.submit(
            cx,
            move |sessions| {
                let (result, terminals) = sessions.action(|session| {
                    session
                        .start_profile(&root, size.0, size.1, profile)
                        .map(|_| ())
                });
                Ok((
                    result,
                    sessions.version(),
                    terminals,
                    sessions.owners().clone(),
                ))
            },
            move |feature, result, cx| {
                if !feature.requests.finish_action(token) {
                    return;
                }
                match result {
                    Ok((result, version, terminals, owners)) => {
                        feature.apply_projection(version, terminals, owners);
                        feature.selected =
                            feature.terminals.last().map(|terminal| terminal.id.clone());
                        if result.is_ok()
                            && let Some(id) = feature.selected.clone()
                        {
                            // 初回描画で同じサイズを求めるため、直後の resize を省く。
                            if feature.pending_size.is_some() {
                                feature.last_size = Some((id.clone(), size));
                            }
                            cx.emit(TerminalFeatureEvent::Started(id));
                        }
                        feature.message = result.err().unwrap_or_default();
                        feature.message_from_poll = false;
                    }
                    Err(error) => {
                        feature.message = error;
                        feature.message_from_poll = false;
                    }
                }
                // 起動を試みた後は、タブを閉じるかコンテキストが変わるまで自動起動を繰り返さない。
                feature.auto_start = AutoStart::Finished;
                cx.notify();
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.message = error;
            self.message_from_poll = false;
            self.auto_start = AutoStart::Finished;
            cx.notify();
        }
    }
}
