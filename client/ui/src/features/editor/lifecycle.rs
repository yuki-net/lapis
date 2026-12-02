use super::*;

impl Editor {
    /// Host の変更通知だけを契機に同期する Editor を作る。
    /// 通知が無い接続では `connection` が `None` になり、明示操作だけで更新する。
    pub(crate) fn new_with_subscription(
        worker: ClientWorker<DocumentClient>,
        connection: Option<std::sync::Arc<dyn DocumentConnection>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let editor = Self::new_with_initial_snapshot(worker, connection.is_none(), cx);
        if let Some(connection) = connection {
            editor.start_subscription(connection, cx);
        }
        editor
    }

    /// Creates a local editor view over an existing worker.
    ///
    /// With `initial_snapshot`, requests one snapshot immediately. Otherwise,
    /// snapshots must be supplied by the host.
    pub(crate) fn new_with_initial_snapshot(
        worker: ClientWorker<DocumentClient>,
        initial_snapshot: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Self {
            syntax_worker: ClientWorker::new(syntax::SyntaxCache::default()),
            syntax_generation: Default::default(),
            syntax_busy: false,
            syntax_lines: None,
            line_widths: widths::LineWidths::new(&Document::new()),
            session: Document::new(),
            document_id: None,
            worker,
            generation: 0,
            snapshot_sequence: 0,
            host: 0,
            excluded_documents: Vec::new(),
            only_documents: None,
            recovery: false,
            recovering: false,
            enabled: true,
            edit_epoch: None,
            in_flight: 0,
            group_sync_pending: false,
            shared_active: DeferredSharedActive::default(),
            sync_pending: false,
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            status: String::new(),
            owner: None,
            is_owner: false,
            focus_handle: cx.focus_handle(),
            is_selecting: false,
            last_editor_bounds: None,
            last_line_layouts: Vec::new(),
            editor_scroll: ScrollState::new(),
            search_matches: Vec::new(),
            views: HashMap::new(),
            scroll_positions: HashMap::new(),
        };
        if initial_snapshot {
            editor.submit(false, |_| Ok(()), cx);
        }
        editor
    }

    /// Host の変更通知で同期する。初回と再接続時は1度取り直す。
    pub(super) fn start_subscription(
        &self,
        connection: std::sync::Arc<dyn DocumentConnection>,
        cx: &mut Context<Self>,
    ) {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                let Some(mut subscription) = connection.subscribe() else {
                    // 購読できない接続でも初回取得は行う。
                    let _ = this.update(cx, |editor, cx| editor.request_sync(cx));
                    return;
                };
                // 購読開始前の変更を回収する。
                if this
                    .update(cx, |editor, cx| editor.request_sync(cx))
                    .is_err()
                {
                    return;
                }
                loop {
                    let (next, outcome) = executor
                        .spawn(async move {
                            let outcome = subscription.recv_timeout(Duration::from_secs(1));
                            (subscription, outcome)
                        })
                        .await;
                    subscription = next;
                    match outcome {
                        Ok(true) => {
                            if this
                                .update(cx, |editor, cx| editor.request_sync(cx))
                                .is_err()
                            {
                                return;
                            }
                        }
                        Ok(false) => {}
                        // 通知の欠落・切断。再同期してから購読し直す。
                        Err(_) => break,
                    }
                }
                if this
                    .update(cx, |editor, cx| editor.request_sync(cx))
                    .is_err()
                {
                    return;
                }
                Timer::after(Duration::from_secs(2)).await;
            }
        })
        .detach();
    }

    /// 未確定の操作中は完了後に1回だけ同期する。
    pub(crate) fn request_sync(&mut self, cx: &mut Context<Self>) {
        if self.recovery {
            return;
        }
        if self.in_flight > 0 {
            self.sync_pending = true;
            return;
        }
        if !self.submit_with_recovery(true, false, |_| Ok(()), cx) {
            self.sync_pending = true;
        }
    }
}
