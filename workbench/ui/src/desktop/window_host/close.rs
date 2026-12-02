use super::*;
use crate::client_adapter::{ClientWorker, DocumentClient, PersistedView};
use desktop_client::{DocumentAction, DocumentCloseDisposition};

type ClosedGroup = (
    Entity<WindowGroup>,
    ClientSnapshot,
    Vec<HostId>,
    HostId,
    Vec<PanelTab>,
);

type Decision = (
    DocumentId,
    DocumentCloseDisposition,
    types::document::Revision,
);

struct CloseRequest {
    group: Entity<WindowGroup>,
    worker: ClientWorker<DocumentClient>,
    view: PersistedView,
    snapshot: Option<std::sync::mpsc::Receiver<Result<ClientSnapshot, String>>>,
    host: HostId,
    documents: Option<Vec<DocumentId>>,
    close_tools: Vec<PanelTab>,
    confirm_tools: Option<[String; 4]>,
    placements: HashMap<DocumentId, HostId>,
    windows: Vec<HostId>,
    remote: bool,
}

struct ClosePlan {
    request: CloseRequest,
    decisions: Vec<Decision>,
    saves: Vec<DocumentId>,
}

impl DesktopRoot {
    /// Captures close targets and queues a snapshot after earlier worker operations.
    ///
    /// `document` targets one owned tab; otherwise the root targets its entire group
    /// and a child targets itself. Returns an error if closing, the target is not owned
    /// by the host, or the worker cannot accept the request. Recovery is checked again
    /// after the queued snapshot has drained, so a reconciliation retry cannot discard
    /// an editor-only draft.
    fn close_request(
        &self,
        host: HostId,
        documents: Option<Vec<DocumentId>>,
        cx: &gpui::App,
    ) -> Result<CloseRequest, String> {
        let group = self.group.read(cx);
        if group.closing {
            return Err("Windowの終了処理中です".into());
        }
        if !group.synchronization_required
            && group
                .members
                .values()
                .any(|member| member.editor.read(cx).needs_recovery())
        {
            return Err("未確定の入力を新しい文書へ退避・復旧してから閉じてください".into());
        }
        let owned = group.documents(host);
        if documents
            .as_ref()
            .is_some_and(|ids| ids.iter().any(|id| !owned.contains(id)))
        {
            return Err("このWindowには対象のタブがありません".into());
        }
        let windows = if documents.is_some() {
            vec![]
        } else if host == ROOT_HOST {
            group.members.keys().copied().collect()
        } else {
            vec![host]
        };
        let confirm_tools = windows
            .iter()
            .filter_map(|id| group.members.get(id))
            .map(|member| member.shell.read(cx))
            .find(|shell| shell.running_work_requires_confirmation(cx))
            .map(|shell| {
                [
                    shell.t("window.close-resource.title"),
                    shell.t("window.close-resource.message"),
                    shell.t("tab.close-resource.confirm"),
                    shell.t("tab.close-resource.cancel"),
                ]
            });
        Ok(CloseRequest {
            group: self.group.clone(),
            worker: self.worker.clone(),
            view: self.persisted_view(cx),
            snapshot: Some(self.worker.try_request(|client| {
                // 先行入力が失敗していれば、UIへのエラー到着前でも終了を止める。
                client
                    .edit_chain
                    .apply(client.edit_chain.epoch(), || Ok(()))?;
                client.snapshot()
            })?),
            host,
            documents,
            close_tools: Vec::new(),
            confirm_tools,
            placements: group
                .layout
                .tabs
                .iter()
                .filter_map(|(tab, (owner, _))| match tab {
                    PanelTab::Document(id) => Some((id.clone(), *owner)),
                    _ => None,
                })
                .collect(),
            windows,
            remote: self.remote_path_scope(cx).is_some(),
        })
    }

    /// Starts the approval and save flow for one tab, a child window, or the root's entire group.
    /// Request failures become status messages without starting the close flow.
    pub(crate) fn close_hosts(
        &mut self,
        host: HostId,
        document: Option<DocumentId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = &document {
            let tab = PanelTab::Document(id.clone());
            if self
                .group
                .read(cx)
                .members
                .get(&host)
                .is_some_and(|member| member.shell.read(cx).shell.layout.tab_is_pinned(&tab))
            {
                return;
            }
        }
        match self.close_request(host, document.map(|id| vec![id]), cx) {
            Ok(request) => self.start_close(vec![request], window, cx),
            Err(error) => self.set_status(error, cx),
        }
    }

    pub(crate) fn close_tabs(
        &mut self,
        host: HostId,
        tabs: Vec<PanelTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group = self.group.read(cx);
        let Some(member) = group.members.get(&host) else {
            return;
        };
        let shell = member.shell.read(cx);
        let tabs = tabs
            .into_iter()
            .filter(|tab| {
                let owned = match tab {
                    PanelTab::Document(_) => group
                        .layout
                        .tabs
                        .get(tab)
                        .is_some_and(|(owner, _)| *owner == host),
                    PanelTab::Tool { .. } => shell.shell.layout.panel_for_tab(tab).is_some(),
                };
                owned && !shell.shell.layout.tab_is_pinned(tab)
            })
            .collect::<Vec<_>>();
        let confirm_tools = tabs
            .iter()
            .any(|tab| shell.tool_close_requires_confirmation(tab, cx))
            .then(|| {
                [
                    shell.t("tab.close-resource.title"),
                    shell.t("tab.close-resource.message"),
                    shell.t("tab.close-resource.confirm"),
                    shell.t("tab.close-resource.cancel"),
                ]
            });
        let documents: Vec<_> = tabs
            .iter()
            .filter_map(|tab| match tab {
                PanelTab::Document(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        let tools = tabs
            .into_iter()
            .filter(|tab| matches!(tab, PanelTab::Tool { .. }))
            .collect::<Vec<_>>();
        if documents.is_empty() && tools.is_empty() {
            return;
        }
        match self.close_request(host, Some(documents), cx) {
            Ok(mut request) => {
                request.close_tools = tools;
                request.confirm_tools = confirm_tools;
                self.start_close(vec![request], window, cx);
            }
            Err(error) => self.set_status(error, cx),
        }
    }

    /// Collects all root groups for a shared approval and save flow before closing their windows.
    /// A request or window-access failure reports status and aborts before closing starts.
    pub(crate) fn close_application(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut requests = match self.close_request(ROOT_HOST, None, cx) {
            Ok(request) => vec![request],
            Err(error) => {
                self.set_status(error, cx);
                return;
            }
        };
        let own = cx.entity_id();
        let own_windows = self
            .group
            .read(cx)
            .members
            .values()
            .map(|member| member.handle)
            .collect::<Vec<_>>();
        for handle in cx.windows() {
            if own_windows.contains(&handle) {
                continue;
            }
            let result = handle.update(cx, |view, _, cx| {
                let entity = view.downcast::<DesktopRoot>().ok()?;
                if entity.entity_id() == own {
                    return None;
                }
                Some(entity.read(cx).close_request(ROOT_HOST, None, cx))
            });
            match result {
                Ok(Some(Ok(request))) => requests.push(request),
                Ok(Some(Err(error))) => {
                    self.set_status(error, cx);
                    return;
                }
                Err(error) => {
                    self.set_status(error.to_string(), cx);
                    return;
                }
                Ok(None) => {}
            }
        }
        self.start_close(requests, window, cx);
    }

    /// Disables group editors while collecting decisions, saving, validating, and closing attachments.
    ///
    /// Decisions and saves finish before any close; shared documents are prompted,
    /// saved, and discarded at most once. Cancellation or errors restore input and
    /// report status. Completed saves and attachment closes are not rolled back
    /// after a later failure. Native windows are removed only after every plan succeeds.
    fn start_close(
        &mut self,
        requests: Vec<CloseRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for request in &requests {
            set_closing(&request.group, true, cx);
        }
        let handle = window.window_handle();
        let mut recovery = requests
            .iter()
            .map(|request| (request.group.clone(), request.worker.clone(), true))
            .collect::<Vec<_>>();
        // 別Rootが共有正本を表示している場合も、保存・破棄後の状態を渡す。
        let own = cx.entity_id();
        for handle in cx.windows() {
            let _ = handle.update(cx, |view, _, cx| {
                if let Ok(entity) = view.downcast::<DesktopRoot>() {
                    if entity.entity_id() == own {
                        return;
                    }
                    let root = entity.read(cx);
                    if !root.group.read(cx).closing
                        && !recovery.iter().any(|(group, _, _)| group == &root.group)
                    {
                        recovery.push((root.group.clone(), root.worker.clone(), false));
                    }
                }
            });
        }
        cx.spawn(async move |this, cx| {
            let result: Result<Vec<ClosedGroup>, String> = async {
                let mut plans = Vec::new();
                let mut approvals = HashMap::new();
                let mut save_paths = HashMap::new();
                // 全グループの判断が揃うまで保存・破棄・closeを実行しない。
                for mut request in requests {
                    if let Some([title, message, confirm, cancel]) = request.confirm_tools.take() {
                        let receiver = handle.update(cx, |_, window, cx| {
                            window.prompt(gpui::PromptLevel::Warning, &title, Some(&message),
                                &[gpui::PromptButton::new(confirm), gpui::PromptButton::cancel(cancel)], cx)
                        }).map_err(|e| e.to_string())?;
                        if !matches!(receiver.await, Ok(0)) {
                            return Err("終了をキャンセルしました".into());
                        }
                    }
                    let snapshot = wait_client(request.snapshot.take().unwrap()).await?;
                    this.update(cx, |_, cx| request.group.update(cx, |group, cx| group.publish_reconciled(snapshot.clone(), cx)))
                        .map_err(|e| e.to_string())?;
                    // Snapshot公開でグループの同期必須状態は解除できるが、Editor個別の
                    // 復旧待ち入力は解決しない。入力処理が落ち着くまで待ってから復旧を
                    // 再確認し、残っていればCloseを拒否する。編集チェーンが正常でも、
                    // すべてのローカル入力が保存済みとは限らないためである。
                    loop {
                        let pending = this
                            .update(cx, |_, cx| {
                                request
                                    .group
                                    .read(cx)
                                    .members
                                    .values()
                                    .any(|member| member.editor.read(cx).has_in_flight())
                            })
                            .map_err(|e| e.to_string())?;
                        if !pending {
                            break;
                        }
                        crate::timer::Timer::after(std::time::Duration::from_millis(16)).await;
                    }
                    let recovery_required = this
                        .update(cx, |_, cx| {
                            request
                                .group
                                .read(cx)
                                .members
                                .values()
                                .any(|member| member.editor.read(cx).needs_recovery())
                        })
                        .map_err(|e| e.to_string())?;
                    if recovery_required {
                        return Err("未確定の入力を新しい文書へ退避・復旧してから閉じてください".into());
                    }
                    let mut decisions = Vec::new();
                    let mut saves = Vec::new();
                    for tab in snapshot.tabs.iter().filter(|tab| request.documents.as_ref().map_or_else(
                        || request.host == ROOT_HOST || request.placements.get(&tab.id).copied().or_else(|| snapshot.document_owners.get(&tab.id).copied()).unwrap_or(ROOT_HOST) == request.host, |ids| ids.contains(&tab.id)))
                    {
                        let cache = snapshot.documents.iter().find(|cache| cache.id == tab.id).ok_or("文書の状態を取得できません")?;
                        let answer = if let Some((answer, revision)) = approvals.get(&tab.id) {
                            if *revision != cache.document.revision() { return Err("Windowの確認中に文書が変更されました".into()); }
                            *answer
                        } else if tab.dirty {
                            let title = format!("{} を閉じますか？", tab.display_name);
                            let receiver = this.update(cx, |_, cx| handle.update(cx, |_, window, cx| {
                                window.prompt(gpui::PromptLevel::Warning, &title,
                                    Some("未保存の変更を保存するか、破棄するかを選択してください。"),
                                    &[gpui::PromptButton::new("Save"), gpui::PromptButton::new("Discard"), gpui::PromptButton::cancel("Cancel")], cx)
                            })).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
                            receiver.await.map_err(|e| e.to_string())?
                        } else { 0 };
                        approvals.insert(tab.id.clone(), (answer, cache.document.revision()));
                        if answer > 1 { return Err("終了をキャンセルしました".into()); }
                        if tab.dirty && answer == 0 && tab.path.is_none() && request.remote && !save_paths.contains_key(&tab.id) {
                            let root = snapshot.root.clone().ok_or("保存先のWorkspaceがありません")?;
                            let receiver = handle.update(cx, |_, window, cx| this.update(cx, |owner, cx| {
                                owner.request_close_path(window, cx)
                            })).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
                            let input = wait_client(receiver).await?;
                            save_paths.insert(tab.id.clone(), (root, input));
                        }
                        if tab.dirty && answer == 0 { saves.push(tab.id.clone()); }
                        decisions.push((tab.id.clone(), if answer == 1 { DocumentCloseDisposition::DiscardChanges } else { DocumentCloseDisposition::PreserveChanges }, cache.document.revision()));
                    }
                    plans.push(ClosePlan { request, decisions, saves });
                }
                let mut saved = std::collections::HashSet::new();
                for plan in &plans {
                    let decisions = plan.decisions.clone();
                    let saves = plan.saves.iter().filter(|id| saved.insert((*id).clone())).cloned().collect::<Vec<_>>();
                    let save_paths = save_paths.clone();
                    let receiver = plan.request.worker.try_request(move |client| {
                        for (id, _, revision) in &decisions {
                            if client.editor.document_connection().attach(id).map_err(|e| e.to_string())?.document.revision() != *revision {
                                return Err("確認後に文書が変更されました".into());
                            }
                        }
                        for id in saves {
                            if !client.editor.select_document_for_operation(&id) { return Err("対象文書が閉じられました".into()); }
                            if let Some((root, input)) = save_paths.get(&id) {
                                let path = client.editor.workspace_path(root, input).map_err(|e| e.to_string())?;
                                client.editor.save_document_to(path).map_err(|e| e.to_string())?;
                            } else if client.editor.save_document().map_err(|e| e.to_string())? == DocumentAction::Cancelled {
                                return Err("保存をキャンセルしました".into());
                            }
                        }
                        client.editor.validate_document_closes(&decisions).map_err(|e| e.to_string())
                    })?;
                    wait_client(receiver).await?;
                }
                let mut results = Vec::new();
                let mut committed = std::collections::HashSet::new();
                for plan in plans {
                    let ClosePlan { request, mut decisions, .. } = plan;
                    let ids = decisions.iter().map(|(id, _, _)| id.clone()).collect::<Vec<_>>();
                    let previous = committed.clone();
                    let view = request.view;
                    let receiver = request.worker.try_request(move |client| {
                        for (id, disposition, revision) in &mut decisions {
                            if previous.contains(id) {
                                // 別Rootと共有する正本の破棄は一度だけ。以降はcleanなattachmentだけを閉じる。
                                *disposition = DocumentCloseDisposition::PreserveChanges;
                                *revision = client.editor.document_connection().attach(id).map_err(|e| e.to_string())?.document.revision();
                            }
                        }
                        // 操作結果・永続化・Snapshotは互いの結果を隠さない。
                        Ok(client.close_documents(&decisions, view))
                    })?;
                    let report = wait_client(receiver).await?;
                    let error = report.error();
                    let snapshot = report.snapshot;
                    this.update(cx, |_, cx| request.group.update(cx, |group, cx| group.publish_reconciled(snapshot.clone(), cx)))
                        .map_err(|e| e.to_string())?;
                    if let Some(error) = error { return Err(error); }
                    committed.extend(ids);
                    results.push((request.group, snapshot, request.windows, request.host, request.close_tools));
                }
                Ok(results)
            }.await;
            // 保存・破棄・他Rootの操作も正本を変え得る。全対象を同期する。
            let mut refreshes = Vec::new();
            for (group, worker, participant) in recovery {
                let refresh = match worker.try_request(|client| Ok(client.reconcile_snapshot())) {
                    Ok(receiver) => wait_client(receiver).await,
                    Err(error) => Err(error),
                };
                refreshes.push((group, refresh, participant));
            }
            let _ = this.update(cx, |root, cx| {
                let mut result = result;
                for (group, refresh, participant) in refreshes {
                    match refresh {
                        Ok(snapshot) => {
                            if participant && let Some(error) = &snapshot.synchronization_error {
                                append_error(&mut result, error.clone());
                            }
                            group.update(cx, |group, cx| group.publish_reconciled(snapshot, cx));
                        }
                        Err(error) => {
                            group.update(cx, |group, cx| {
                                group.synchronization_required = true;
                                group.status = error.clone();
                                cx.notify();
                            });
                            if participant { append_error(&mut result, error); }
                        }
                    }
                    if participant { set_closing(&group, false, cx); }
                }
                match result {
                    Err(error) => {
                        root.set_status(error, cx);
                    }
                    Ok(results) => {
                        let mut handles = Vec::new();
                        for (group, snapshot, windows, host, tools) in results {
                            let target = group.read(cx).members.get(&host).map(|member| member.shell.clone());
                            if let Some(shell) = target {
                                shell.update(cx, |shell, cx| shell.close_tools_after_batch(&tools, cx));
                            }
                            group.update(cx, |group, cx| {
                                group.publish_reconciled(snapshot, cx);
                                for id in windows {
                                    if let Some(member) = group.members.remove(&id) { handles.push(member.handle); }
                                    group.layout.remove_window(id);
                                }
                                cx.notify();
                            });
                        }
                        for handle in handles { let _ = handle.update(cx, |_, window, _| window.remove_window()); }
                    }
                }
            });
        }).detach();
    }
}

/// Publishes a group's closing state and disables or enables all member editors accordingly.
fn set_closing(group: &Entity<WindowGroup>, closing: bool, cx: &mut gpui::App) {
    let members = group.update(cx, |group, cx| {
        group.closing = closing;
        cx.notify();
        group
            .members
            .values()
            .map(|member| (member.editor.clone(), member.shell.clone()))
            .collect::<Vec<_>>()
    });
    for (editor, shell) in members {
        shell.update(cx, |shell, cx| shell.set_tab_mutations_blocked(closing, cx));
        let enabled = !closing && !group.read(cx).synchronization_required;
        editor.update(cx, |editor, cx| editor.set_enabled(enabled, cx));
    }
}

fn append_error<T>(result: &mut Result<T, String>, error: String) {
    match result {
        Err(existing) if *existing != error => {
            existing.push_str("; ");
            existing.push_str(&error);
        }
        Err(_) => {}
        Ok(_) => *result = Err(error),
    }
}
