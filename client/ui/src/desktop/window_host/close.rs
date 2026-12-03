use super::*;
use crate::client_adapter::{ClientWorker, DocumentClient, PersistedView};
use client_state::{DocumentAction, DocumentCloseDisposition};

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
    protocol_types::document::Revision,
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
}

mod start;
