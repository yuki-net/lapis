use super::*;

impl TerminalFeature {
    pub(crate) fn discover(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let token = self.requests.begin_action();
        let admitted = self.worker.submit(
            cx,
            move |sessions| {
                sessions
                    .session
                    .discover(&root)
                    .map_err(|error| error.to_string())
            },
            move |feature, result, cx| {
                if feature.requests.finish_action(token) {
                    match result {
                        Ok(terminals) => {
                            feature.discovered = terminals;
                            feature.message.clear();
                        }
                        Err(error) => feature.message = error,
                    }
                    cx.notify();
                }
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.message = error;
            cx.notify();
        }
    }

    pub(crate) fn attach(
        &mut self,
        id: protocol_types::terminal::TerminalId,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let selected = id.clone();
        let token = self.requests.begin_action();
        let admitted = self.worker.submit(
            cx,
            move |sessions| {
                let (outcome, terminals) = sessions.action(|session| session.attach(&root, &id));
                Ok((
                    outcome,
                    sessions.version(),
                    terminals,
                    sessions.owners().clone(),
                ))
            },
            move |feature, result, cx| {
                if feature.requests.finish_action(token) {
                    match result {
                        Ok((outcome, version, terminals, owners)) => {
                            if outcome.is_ok() {
                                feature.selected = Some(selected);
                            }
                            feature.apply_projection(version, terminals, owners);
                            feature.message = outcome.err().unwrap_or_default();
                        }
                        Err(error) => feature.message = error,
                    }
                    cx.notify();
                }
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.message = error;
            cx.notify();
        }
    }

    pub(crate) fn claim(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(id) = self.active_id() else { return };
        self.operate(move |session| session.claim(&id), cx);
    }

    /// アクティブな Terminal の幅優先権を取る。フォーカス時とクリック時に使う。
    /// 失敗時は `operate` がエラーを status message に出す。
    pub(crate) fn take_over(&mut self, cx: &mut gpui::Context<Self>) {
        self.claim(cx);
    }

    pub(crate) fn release(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(id) = self.active_id() else { return };
        self.operate(move |session| session.release(&id), cx);
    }

    /// 優先権のないウィンドウで、全体フィットから一段拡大する。
    pub(crate) fn zoom_in(&mut self, cx: &mut gpui::Context<Self>) {
        if self.foreign_priority().is_none() || self.zoom >= crate::view::MAX_ZOOM_STEP {
            return;
        }
        self.zoom = self.zoom.saturating_add(1);
        cx.notify();
    }

    /// 一段縮小する。0 は全体フィット。
    pub(crate) fn zoom_out(&mut self, cx: &mut gpui::Context<Self>) {
        if self.zoom == 0 {
            return;
        }
        self.zoom = self.zoom.saturating_sub(1);
        cx.notify();
    }

    /// 全体フィットへ戻す。
    pub(crate) fn zoom_reset(&mut self, cx: &mut gpui::Context<Self>) {
        if self.zoom == 0 {
            return;
        }
        self.zoom = 0;
        cx.notify();
    }

    pub(crate) fn resize(&mut self, columns: u16, rows: u16, cx: &mut gpui::Context<Self>) {
        let Some(id) = self.active_id() else { return };
        self.operate(move |session| session.resize(&id, columns, rows), cx);
    }

    pub(super) fn operate(
        &mut self,
        operation: impl FnOnce(&mut TerminalSession) -> Result<(), TerminalError> + Send + 'static,
        cx: &mut gpui::Context<Self>,
    ) {
        let token = self.requests.begin_action();
        let admitted = self.worker.submit(
            cx,
            move |sessions| {
                let (outcome, terminals) = sessions.action(operation);
                Ok((
                    outcome,
                    sessions.version(),
                    terminals,
                    sessions.owners().clone(),
                ))
            },
            move |feature, result, cx| {
                if feature.requests.finish_action(token) {
                    match result {
                        Ok((outcome, version, terminals, owners)) => {
                            feature.apply_projection(version, terminals, owners);
                            feature.message = outcome.err().unwrap_or_default();
                        }
                        Err(error) => feature.message = error,
                    }
                    feature.message_from_drain = false;
                    cx.notify();
                }
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.message = error;
            self.message_from_drain = false;
            cx.notify();
        }
    }
    /// push された状態変化を worker 上で反映し、表示を更新する。
    pub(super) fn drain_events(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(token) = self.requests.begin_drain() else {
            return;
        };
        let admitted = self.worker.submit(
            cx,
            |sessions| Ok(sessions.drain_projection()),
            move |feature, result, cx| {
                if !feature.requests.finish_drain(token) {
                    return;
                }
                match result {
                    // 変化がなければ投影も再描画もしない。snapshot は worker 上でも
                    // 複製していないため、この経路は UI 側の状態に触らない。
                    Ok(DrainProjection::Unchanged) => feature.clear_drain_message(cx),
                    Ok(DrainProjection::Changed {
                        version,
                        terminals,
                        owners,
                        error,
                    }) => {
                        feature.apply_projection(version, terminals, owners);
                        match error {
                            Some(error) => {
                                feature.message = error;
                                feature.message_from_drain = true;
                            }
                            None => feature.clear_drain_message(cx),
                        }
                        feature.request_output_render(cx);
                    }
                    Err(error) => {
                        feature.message = error;
                        feature.message_from_drain = true;
                        cx.notify();
                    }
                }
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_drain(token);
            self.message = error;
            self.message_from_drain = true;
            cx.notify();
        }
    }

    /// 取り込みが表示した message だけを消す。表示が実際に変わるときだけ再描画する。
    pub(super) fn clear_drain_message(&mut self, cx: &mut gpui::Context<Self>) {
        if self.message_from_drain {
            self.message.clear();
            self.message_from_drain = false;
            cx.notify();
        }
    }

    pub(crate) fn open_menu(
        &mut self,
        anchor: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut gpui::Context<Self>,
    ) {
        self.context_anchor = anchor;
        self.context_menu = anchor.map(|_| ());
        cx.notify();
    }

    pub(crate) fn send_clipboard(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        self.send_input(TerminalInput::Paste(text), cx);
    }
}
