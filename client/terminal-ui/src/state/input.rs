use super::*;

impl TerminalFeature {
    pub(crate) fn send_text(&mut self, text: String, cx: &mut gpui::Context<Self>) {
        self.send_input(TerminalInput::Text(text), cx);
    }

    pub(crate) fn send_input(&mut self, input: TerminalInput, cx: &mut gpui::Context<Self>) {
        let Some(id) = self.active_id() else { return };
        // 非 owner の間は入力しない（Host 側も拒否する）。案内の表示中に未送信入力を溜めない。
        if self.foreign_owner().is_some() {
            return;
        }
        match input {
            TerminalInput::Text(text) => {
                self.queue_mut(&id).enqueue_text(text);
                self.schedule_input_flush(cx);
            }
            input @ (TerminalInput::Key(_) | TerminalInput::Paste(_)) => {
                self.queue_mut(&id).enqueue_immediate(input);
                // Key/Paste は待ち Text を同じ batch に含めて即時送る。
                self.flush_terminal_input(id, cx);
            }
        }
    }

    pub(super) fn queue_mut(
        &mut self,
        id: &protocol_types::terminal::TerminalId,
    ) -> &mut crate::input::TerminalInputQueue {
        let index = match self.inputs.iter().position(|(terminal, _)| terminal == id) {
            Some(index) => index,
            None => {
                self.inputs.push((id.clone(), Default::default()));
                self.inputs.len() - 1
            }
        };
        &mut self.inputs[index].1
    }

    /// 待ち Text を 1 frame 程度まとめて送る。
    pub(super) fn schedule_input_flush(&mut self, cx: &mut gpui::Context<Self>) {
        if self.input_flush_scheduled {
            return;
        }
        self.input_flush_scheduled = true;
        cx.spawn(async move |this, cx| {
            client_ui_kit::timer::Timer::after(crate::input::INPUT_BATCH_DELAY).await;
            this.update(cx, |feature, cx| {
                feature.input_flush_scheduled = false;
                feature.flush_pending_inputs(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn flush_pending_inputs(&mut self, cx: &mut gpui::Context<Self>) {
        let ids = self
            .inputs
            .iter()
            .filter(|(_, queue)| queue.has_pending() && !queue.has_in_flight())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            self.flush_terminal_input(id, cx);
        }
    }

    pub(super) fn flush_terminal_input(
        &mut self,
        id: protocol_types::terminal::TerminalId,
        cx: &mut gpui::Context<Self>,
    ) {
        let sequence = self.input_sequence;
        let Some(batch) = self
            .inputs
            .iter_mut()
            .find(|(terminal, _)| terminal == &id)
            .and_then(|(_, queue)| queue.begin_flush(sequence))
        else {
            return;
        };
        self.input_sequence = batch
            .sequence
            .checked_add(1)
            .expect("terminal input sequence overflow");
        let input_count = batch.inputs.len();
        let inputs = batch.inputs;
        let terminal = id.clone();
        let completed = id.clone();
        let admitted = self.worker.submit(
            cx,
            move |sessions| Ok(sessions.session.input_batch(&terminal, &inputs)),
            move |feature, result, cx| {
                let (applied, error) = match result {
                    Ok(Ok(())) => (input_count, None),
                    Ok(Err(failure)) => (failure.applied, Some(failure.message)),
                    Err(error) => (0, Some(error)),
                };
                feature.finish_input_batch(&completed, sequence, applied, error, cx);
            },
        );
        if let Err(error) = admitted {
            self.finish_input_batch(&id, sequence, 0, Some(error), cx);
        }
    }

    pub(super) fn finish_input_batch(
        &mut self,
        id: &protocol_types::terminal::TerminalId,
        sequence: u64,
        applied: usize,
        error: Option<String>,
        cx: &mut gpui::Context<Self>,
    ) {
        let outcome = {
            let Some((_, queue)) = self.inputs.iter_mut().find(|(terminal, _)| terminal == id)
            else {
                return;
            };
            match error {
                Some(error) => {
                    if !queue.fail(sequence, applied) {
                        return;
                    }
                    Err(error)
                }
                None => {
                    if !queue.succeed(sequence) {
                        return;
                    }
                    Ok((queue.should_flush_now(), queue.has_pending()))
                }
            }
        };
        match outcome {
            Err(error) => {
                self.message = error.clone();
                self.input_error = Some((id.clone(), error));
                self.message_from_poll = false;
                if self.input_recovery {
                    // 再同期後の再送も失敗したため、自動再試行を止める。
                    // 未送信入力は保持し、次の入力で再開する。
                    self.input_recovery = false;
                } else {
                    self.input_recovery = true;
                    self.resync_inputs(cx);
                }
            }
            Ok((flush_now, has_pending)) => {
                self.input_recovery = false;
                let matches = matches!(
                    self.input_error.as_ref(),
                    Some((terminal, error)) if terminal == id && error == &self.message
                );
                if matches {
                    self.input_error = None;
                    self.message.clear();
                }
                if flush_now {
                    self.flush_terminal_input(id.clone(), cx);
                } else if has_pending {
                    self.schedule_input_flush(cx);
                }
            }
        }
        cx.notify();
    }

    /// 入力失敗後に端末状態を再同期し、未受理入力を順序どおり再送する。
    pub(super) fn resync_inputs(&mut self, cx: &mut gpui::Context<Self>) {
        if self.resyncing_inputs {
            return;
        }
        self.resyncing_inputs = true;
        let token = self.requests.begin_action();
        let epoch = self.input_epoch;
        let admitted = self.worker.submit(
            cx,
            |sessions| {
                let outcome = sessions.refresh().map_err(|error| error.to_string());
                Ok((
                    outcome,
                    sessions.version(),
                    sessions.session.terminals().to_vec(),
                    sessions.owners().clone(),
                ))
            },
            move |feature, result, cx| {
                let accepted = feature.requests.finish_action(token);
                if feature.input_epoch != epoch {
                    // コンテキストが切り替わった。フラグは set_context が初期化済み。
                    return;
                }
                // 後続 action（resize / claim / operate 等）に追い越されても、
                // 再同期中フラグと未送信入力の再送は必ず完了させる。
                feature.resyncing_inputs = false;
                if accepted {
                    match result {
                        Ok((Ok(_), version, terminals, owners)) => {
                            feature.apply_projection(version, terminals, owners);
                        }
                        Ok((Err(error), version, terminals, owners)) => {
                            feature.apply_projection(version, terminals, owners);
                            feature.input_recovery = false;
                            feature.message = error;
                            feature.message_from_poll = false;
                            cx.notify();
                            return;
                        }
                        Err(error) => {
                            feature.input_recovery = false;
                            feature.message = error;
                            feature.message_from_poll = false;
                            cx.notify();
                            return;
                        }
                    }
                }
                cx.notify();
                feature.flush_pending_inputs(cx);
            },
        );
        if let Err(error) = admitted {
            self.requests.finish_action(token);
            self.resyncing_inputs = false;
            self.input_recovery = false;
            self.message = error;
            self.message_from_poll = false;
            cx.notify();
        }
    }
}
