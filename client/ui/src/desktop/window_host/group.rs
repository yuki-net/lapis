use super::*;

pub(crate) struct HostMember {
    pub handle: gpui::AnyWindowHandle,
    pub editor: Entity<Editor>,
    pub shell: Entity<Shell>,
    pub bounds: gpui::WindowBounds,
}

pub(crate) struct WindowGroup {
    pub layout: GroupLayout,
    pub members: HashMap<HostId, HostMember>,
    pub latest: Option<ClientSnapshot>,
    pub closing: bool,
    pub synchronization_required: bool,
    pub locale: protocol_types::localization::LocaleId,
    pub status: String,
}

impl WindowGroup {
    /// Creates a group with the supplied window, editor, and shell as its root member.
    pub(crate) fn new(
        window: &Window,
        editor: Entity<Editor>,
        shell: Entity<Shell>,
        locale: protocol_types::localization::LocaleId,
    ) -> Self {
        Self {
            layout: GroupLayout::new(),
            members: HashMap::from([(
                ROOT_HOST,
                HostMember {
                    handle: window.window_handle(),
                    editor,
                    shell,
                    bounds: window.window_bounds(),
                },
            )]),
            latest: None,
            closing: false,
            synchronization_required: false,
            locale,
            status: String::new(),
        }
    }

    /// Returns document IDs placed in this host, in unspecified order.
    pub(crate) fn documents(&self, host: HostId) -> Vec<DocumentId> {
        self.layout
            .tabs
            .iter()
            .filter_map(|(tab, (owner, _))| match tab {
                PanelTab::Document(id) if *owner == host => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Accepts a strictly newer snapshot and reconciles document ownership while preserving tab moves.
    /// Notifies observers when workspace, conversation, or document identity, revision, dirty state, or path changes.
    pub(crate) fn publish(&mut self, snapshot: ClientSnapshot, cx: &mut Context<Self>) {
        if self.reconcile(snapshot, false) {
            cx.notify();
        }
    }

    pub(crate) fn publish_reconciled(&mut self, snapshot: ClientSnapshot, cx: &mut Context<Self>) {
        if self.reconcile(snapshot, true) {
            cx.notify();
        }
    }

    pub(super) fn reconcile(&mut self, snapshot: ClientSnapshot, recovered: bool) -> bool {
        if self
            .latest
            .as_ref()
            .is_some_and(|old| old.sequence >= snapshot.sequence)
        {
            return false;
        }
        self.layout.tabs.retain(|tab, _| match tab {
            PanelTab::Document(id) => snapshot.tabs.iter().any(|tab| &tab.id == id),
            PanelTab::Tool { .. } => true,
        });
        for tab in &snapshot.tabs {
            let owner = snapshot
                .document_owners
                .get(&tab.id)
                .copied()
                .unwrap_or(ROOT_HOST);
            self.layout
                .register_tab(PanelTab::Document(tab.id.clone()), owner);
        }
        let was_required = self.synchronization_required;
        self.synchronization_required =
            snapshot.synchronization_error.is_some() || (was_required && !recovered);
        if let Some(error) = &snapshot.synchronization_error {
            self.status = format!("{error}。再度CloseまたはQuitを実行して状態を確認してください");
        }
        let changed = was_required != self.synchronization_required
            || self.latest.as_ref().is_none_or(|old| {
                old.synchronization_error != snapshot.synchronization_error
                    || old.root != snapshot.root
                    || old.conversation != snapshot.conversation
                    || old.documents.len() != snapshot.documents.len()
                    || old.documents.iter().zip(&snapshot.documents).any(|(a, b)| {
                        a.id != b.id
                            || a.document.revision() != b.document.revision()
                            || a.document.is_dirty() != b.document.is_dirty()
                            || a.document.path() != b.document.path()
                    })
            });
        self.latest = Some(snapshot);
        changed
    }

    /// Applies host ownership filters, closing state, and the latest group snapshot to an editor.
    /// The root accepts unassigned documents; detached editors show only their assigned documents.
    pub(crate) fn configure_editor(
        &self,
        host: HostId,
        editor: &Entity<Editor>,
        cx: &mut gpui::App,
    ) {
        let own = self.documents(host);
        let excluded = self
            .layout
            .tabs
            .iter()
            .filter_map(|(tab, (owner, _))| match tab {
                PanelTab::Document(id) if *owner != host => Some(id.clone()),
                _ => None,
            })
            .collect();
        editor.update(cx, |editor, cx| {
            editor.host = host;
            editor.excluded_documents = excluded;
            editor.only_documents = (host != ROOT_HOST).then_some(own);
            editor.set_enabled(!self.closing && !self.synchronization_required, cx);
            if let Some(snapshot) = &self.latest {
                editor.receive_snapshot(snapshot, cx);
            }
        });
    }
}
