use super::*;

impl Editor {
    pub(crate) fn submit(
        &mut self,
        preserve_input: bool,
        operation: impl FnOnce(&mut DocumentClient) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        self.submit_with_recovery(preserve_input, preserve_input, operation, cx)
    }

    /// Queues an operation for this view's active document and records this host as creator of new tabs.
    ///
    /// Returns whether the worker accepted the request, not whether it succeeded.
    /// Disabled or recovery-blocked views reject it. Failures emit status events;
    /// `recover_on_error` retains the draft for recovery after an asynchronous failure.
    /// `preserve_input` preserves selection and composition when the document stays active.
    /// Only the latest submitted generation applies its response to this view.
    pub(super) fn submit_with_recovery(
        &mut self,
        preserve_input: bool,
        recover_on_error: bool,
        operation: impl FnOnce(&mut DocumentClient) -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.enabled {
            return false;
        }
        if self.recovery && !self.recovering {
            cx.emit(EditorEvent::Status(
                "入力の復旧が必要です。文書全体をコピーしてから再読み込みしてください".into(),
            ));
            return false;
        }
        let previous_generation = self.generation;
        self.generation += 1;
        let generation = self.generation;
        self.in_flight += 1;
        let recovering = self.recovering;
        let epoch = self.edit_epoch;
        let target = self.document_id.clone();
        let host = self.host;
        let admitted = self.worker.submit(
            cx,
            move |client| {
                if let Some(target) = target
                    && !client.editor.select_document_for_operation(&target)
                {
                    return Err("対象文書は既に閉じられています".into());
                }
                let epoch = epoch.unwrap_or_else(|| client.edit_chain.epoch());
                let permitted = if recovering {
                    Ok(())
                } else {
                    client.edit_chain.apply(epoch, || Ok(()))
                };
                let before = client
                    .editor
                    .tabs()
                    .into_iter()
                    .map(|tab| tab.id)
                    .collect::<Vec<_>>();
                let result = permitted.and_then(|_| operation(client));
                for tab in client.editor.tabs() {
                    if !before.contains(&tab.id) {
                        client.document_owners.insert(tab.id, host);
                    }
                }
                let current_epoch = client.edit_chain.epoch();
                let broken = client.edit_chain.apply(current_epoch, || Ok(())).is_err();
                Ok((result, broken, client.snapshot()))
            },
            move |editor, result, cx| {
                editor.in_flight = editor.in_flight.saturating_sub(1);
                if editor.generation != generation {
                    editor.notify_idle(cx);
                    return;
                }
                editor.recovering = false;
                let result = result.and_then(|(result, broken, snapshot)| {
                    if broken {
                        editor.recovery = true;
                    }
                    result?;
                    snapshot
                });
                let snapshot = match result {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        editor.status = error.clone();
                        editor.recovery |= recover_on_error || recovering;
                        cx.emit(EditorEvent::Status(error));
                        cx.notify();
                        editor.notify_idle(cx);
                        return;
                    }
                };
                editor.recovery = false;
                editor.edit_epoch = Some(snapshot.edit_epoch);
                if recovering
                    && let Some(allowed) = &mut editor.only_documents
                    && let Some(id) = &snapshot.active
                    && !allowed.contains(id)
                {
                    allowed.push(id.clone());
                }
                let local = editor.local_snapshot(&snapshot);
                editor.accept_snapshot(&local, preserve_input, cx);
                cx.emit(EditorEvent::Snapshot(Box::new(snapshot)));
                cx.notify();
                editor.notify_idle(cx);
            },
        );
        if let Err(error) = admitted {
            self.generation = previous_generation;
            self.in_flight = self.in_flight.saturating_sub(1);
            self.status = error.clone();
            cx.emit(EditorEvent::Status(error));
            cx.notify();
            false
        } else {
            true
        }
    }

    /// Filters tabs by this host's inclusion and exclusion lists, retaining all document caches.
    ///
    /// Selects the snapshot's active tab if visible, then this view's active tab,
    /// then the first visible tab, or none when no tabs remain.
    pub(crate) fn local_snapshot(&self, snapshot: &ClientSnapshot) -> ClientSnapshot {
        let mut snapshot = snapshot.clone();
        snapshot.tabs.retain(|tab| {
            !self.excluded_documents.contains(&tab.id)
                && self
                    .only_documents
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&tab.id))
        });
        snapshot.active = snapshot
            .active
            .clone()
            .filter(|id| snapshot.tabs.iter().any(|tab| &tab.id == id))
            .or_else(|| {
                self.document_id
                    .clone()
                    .filter(|id| snapshot.tabs.iter().any(|tab| &tab.id == id))
            })
            .or_else(|| snapshot.tabs.first().map(|tab| tab.id.clone()));
        for tab in &mut snapshot.tabs {
            tab.active = Some(&tab.id) == snapshot.active.as_ref();
        }
        snapshot
    }

    /// Refreshes an idle view from the group snapshot while preserving its local active tab if visible.
    /// Pending operations or draft recovery defer the refresh.
    pub(crate) fn receive_snapshot(&mut self, snapshot: &ClientSnapshot, cx: &mut Context<Self>) {
        self.group_sync_pending = self.has_pending();
        if !self.has_pending() {
            self.edit_epoch = Some(snapshot.edit_epoch);
            let mut snapshot = snapshot.clone();
            snapshot.active = self.document_id.clone();
            let local = self.local_snapshot(&snapshot);
            self.accept_snapshot(&local, true, cx);
            cx.notify();
        }
    }

    /// 共有された active 文書を反映する。
    ///
    /// 共有 view の適用ではタブ構成と選択中の文書が変わるため、`receive_snapshot`
    /// のように現在の文書を優先せず、snapshot の active をそのまま採用する。
    /// 未確定の入力がある間は active だけを保留し、後の snapshot 受理で反映する。
    /// snapshot 全体を保留すると、入力完了時の新しい snapshot に追い越されて
    /// `accept_snapshot` に拒否され、共有の active が失われるため。
    pub(crate) fn receive_shared_snapshot(
        &mut self,
        snapshot: &ClientSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self.has_pending() {
            // Idle 後の再適用でも共有の active を失わないよう、選択だけを保持する。
            // 本文は置き換えない。
            self.shared_active.defer(snapshot.active.clone());
            self.group_sync_pending = true;
            return;
        }
        self.shared_active.explicit_selection();
        self.group_sync_pending = false;
        self.edit_epoch = Some(snapshot.edit_epoch);
        let local = self.local_snapshot(snapshot);
        self.accept_snapshot(&local, true, cx);
        cx.notify();
    }

    /// 古い世代の応答も含め、待ち処理の解消をHostへ通知する。
    pub(super) fn notify_idle(&mut self, cx: &mut Context<Self>) {
        if self.in_flight == 0 && self.sync_pending && !self.recovery {
            self.sync_pending = false;
            if !self.submit_with_recovery(true, false, |_| Ok(()), cx) {
                self.sync_pending = true;
            }
        }
        if self.in_flight == 0 && self.group_sync_pending {
            self.group_sync_pending = false;
            cx.emit(EditorEvent::Idle);
        }
    }

    /// Applies a snapshot unless its sequence is older than the last accepted one.
    ///
    /// Restores saved selection and scroll on document switches. `preserve_input`
    /// keeps selection and valid composition only when the active document is unchanged;
    /// selection endpoints are clamped to the refreshed document's character length.
    pub(super) fn accept_snapshot(
        &mut self,
        snapshot: &ClientSnapshot,
        preserve_input: bool,
        cx: &mut Context<Self>,
    ) {
        if snapshot.sequence < self.snapshot_sequence {
            return;
        }
        self.snapshot_sequence = snapshot.sequence;
        let mut snapshot = snapshot.clone();
        self.shared_active
            .apply_to(&mut snapshot.active, &snapshot.tabs);
        let snapshot = &snapshot;
        for view in &snapshot.workspace_view.open_documents {
            if let Some(id) = &view.document_id {
                self.scroll_positions
                    .entry(id.clone())
                    .or_insert_with(|| gpui::point(px(view.scroll_x), px(view.scroll_y)));
                self.views.entry(id.clone()).or_insert((
                    view.selection_start..view.selection_end,
                    view.cursor_char == view.selection_start,
                ));
            }
        }
        if let Some(id) = &self.document_id {
            self.scroll_positions
                .insert(id.clone(), self.editor_scroll.handle().offset());
            self.views.insert(
                id.clone(),
                (self.selected_range.clone(), self.selection_reversed),
            );
        }
        let changed_document = self.document_id != snapshot.active;
        self.document_id = snapshot.active.clone();
        if changed_document {
            let offset = self
                .document_id
                .as_ref()
                .and_then(|id| self.scroll_positions.get(id))
                .copied()
                .unwrap_or_else(|| gpui::point(px(0.0), px(0.0)));
            self.editor_scroll.handle().set_offset(offset);
        }
        let previous_revision = self.session.revision();
        let previous_path = self.session.path().map(ToOwned::to_owned);
        let active_cache = snapshot
            .documents
            .iter()
            .find(|cache| Some(&cache.id) == snapshot.active.as_ref());
        self.owner = active_cache.and_then(|cache| cache.owner.clone());
        self.is_owner = active_cache.is_some_and(|cache| cache.is_owner);
        self.session = active_cache
            .map(|cache| cache.document.clone())
            .unwrap_or_default();
        if changed_document
            || previous_revision != self.session.revision()
            || previous_path.as_deref() != self.session.path()
        {
            self.line_widths.refresh(&self.session);
            self.refresh_syntax(cx);
        }
        if changed_document || !preserve_input {
            let (range, reversed) = self
                .document_id
                .as_ref()
                .and_then(|id| self.views.get(id))
                .cloned()
                .unwrap_or((0..0, false));
            self.selected_range =
                range.start.min(self.session.len_chars())..range.end.min(self.session.len_chars());
            self.selection_reversed = reversed;
            self.marked_range = None;
            self.last_line_layouts.clear();
        } else {
            // Undo・Remote 短縮更新後に範囲外カーソルを残さない。
            let len = self.session.len_chars();
            self.selected_range =
                self.selected_range.start.min(len)..self.selected_range.end.min(len);
            self.marked_range = self.marked_range.take().filter(|range| range.end <= len);
            self.last_line_layouts.clear();
        }
        self.views
            .retain(|id, _| snapshot.documents.iter().any(|cache| &cache.id == id));
        self.scroll_positions
            .retain(|id, _| snapshot.documents.iter().any(|cache| &cache.id == id));
    }
}
