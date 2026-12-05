use super::*;
use crate::client_adapter::ClientSnapshot;
use crate::features::terminal::TerminalContext;
use crate::shell::main::ShellPresentation;
use crate::workbench::ViewInstanceKey;
use gpui::Context;

impl DesktopRoot {
    pub(super) fn sync_preview(&mut self, cx: &mut Context<Self>) {
        if !self.shell.read(cx).preview_visible() {
            return;
        }
        let editor = self.editor.read(cx);
        let Some(document_id) = editor.document_id() else {
            if self.preview_revision.take().is_some() {
                self.preview
                    .update(cx, |preview, cx| preview.update(String::new(), cx));
            }
            return;
        };
        let version = (document_id, editor.document().revision());
        if self.preview_revision.as_ref() == Some(&version) {
            return;
        }
        let text = editor.document().content_for_save();
        self.preview_revision = Some(version);
        self.preview
            .update(cx, |preview, cx| preview.update(text, cx));
    }

    /// Updates root feature contexts and shell presentation from a snapshot filtered for this host.
    /// Restores the saved shell layout when the active conversation changes.
    pub(crate) fn apply_snapshot(&mut self, snapshot: &ClientSnapshot, cx: &mut Context<Self>) {
        let previous_conversation = self.conversation.read(cx).context.clone();
        if previous_conversation.as_ref() != Some(&snapshot.conversation) {
            self.workbench.restore_persisted(&snapshot.view.workbench);
            self.shell.update(cx, |shell, cx| {
                shell.restore_view(snapshot.view.clone(), cx)
            });
        }
        let record = snapshot
            .conversations
            .iter()
            .find(|record| record.id == snapshot.conversation);
        self.files
            .update(cx, |files, cx| files.update(snapshot, cx));
        self.resources.update(cx, |resources, cx| {
            resources.set_workspace(snapshot.workspace.clone(), cx)
        });
        // 拡張は Workspace と表示文脈だけを受け取り、意味は自分で決める。
        let context_label = format!(
            "{} · {}",
            record
                .map(|record| format!("{:?}", record.source_role))
                .unwrap_or_default(),
            snapshot
                .root
                .as_ref()
                .map(|root| root.display().to_string())
                .unwrap_or_default()
        );
        for extension in self.extensions.iter_mut() {
            extension.set_workspace(snapshot.workspace.clone(), context_label.clone(), cx);
        }
        self.search.update(cx, |search, cx| {
            search.set_workspace(snapshot.root.clone(), cx)
        });
        self.settings.update(cx, |settings, cx| {
            settings.set_workspace(
                snapshot.root.clone(),
                snapshot
                    .workspace
                    .as_ref()
                    .map(|workspace| workspace.as_str().to_owned()),
                cx,
            )
        });
        // Terminal はタブごとに個体が異なるため、代表として表示中の Terminal タブの
        // 所属を使う。Resource 固定の参照先は各タブ自身が保持する。
        let terminal_key = self
            .shell
            .read(cx)
            .first_active_tab_of(self.terminal_view.as_str())
            .and_then(|tab| ViewInstanceKey::new(tab.stable_view_key()));
        let terminal_scope = terminal_key
            .as_ref()
            .and_then(|key| self.workbench.view_scope(key));
        let terminal_target = terminal_context_target(
            terminal_scope,
            &snapshot.conversation,
            &snapshot.conversations,
        );
        if let Some(target) = terminal_target {
            let root = target
                .record
                .and_then(|record| record.workspace.root.clone());
            let summaries = target
                .record
                .map(|record| record.terminals.clone())
                .unwrap_or_default();
            let conversation = target.conversation;
            self.terminal.borrow_mut().set_context(TerminalContext {
                root: root.clone(),
                conversation: conversation.clone(),
            });
            for entity in self.terminal.borrow().entities() {
                entity.update(cx, |feature, cx| {
                    feature.set_context(root.clone(), conversation.clone(), summaries.clone(), cx)
                });
            }
        }
        self.shell
            .update(cx, |shell, cx| shell.bind_view_resources(cx));
        self.conversation.update(cx, |conversation, cx| {
            conversation.context = Some(snapshot.conversation.clone());
            conversation.update(
                snapshot.conversations.clone(),
                snapshot.projects.clone(),
                snapshot.project_error.clone(),
                snapshot.conversation.clone(),
                cx,
            )
        });
        let editor = self.editor.read(cx);
        let line_ending_version = editor
            .document_id()
            .map(|id| (id, editor.document().revision()));
        let line_ending = match self.line_ending_cache.as_ref() {
            Some((cached, ending)) if line_ending_version.as_ref() == Some(cached) => *ending,
            _ => {
                let ending = if editor.document().contains_crlf() {
                    "CRLF"
                } else {
                    "LF"
                };
                self.line_ending_cache = line_ending_version.map(|version| (version, ending));
                ending
            }
        };
        let workspace_name = self
            .connection
            .as_ref()
            .and_then(|connection| connection.workspace_name.clone())
            .unwrap_or_else(|| snapshot.workspace_name.clone());
        let presentation = ShellPresentation {
            documents: snapshot.tabs.clone(),
            active: snapshot.active.clone(),
            root: snapshot.root.clone(),
            workspace_name,
            workspace_id: snapshot
                .workspace
                .as_ref()
                .map(|workspace| workspace.as_str().to_owned()),
            connection: self.connection.clone(),
            cursor: editor.cursor_line_column(),
            line_ending,
            encoding: editor.document().encoding(),
            recent_workspaces: snapshot
                .conversations
                .iter()
                .filter_map(|record| record.workspace.root.clone())
                .collect(),
        };
        self.shell
            .update(cx, |shell, cx| shell.update_presentation(presentation, cx));
        self.sync_resource_tabs(cx);
        self.sync_resource_manager_visibility(cx);
        self.sync_preview(cx);
    }

    /// HostのWorkbench変更を、未確定の入力を待ってからUIへ反映する。
    pub(super) fn apply_remote_workbench(&mut self, cx: &mut Context<Self>) {
        let Some(watch) = self.workbench_watch.clone() else {
            return;
        };
        let Some((revision, view)) = watch.take_if_changed(self.workbench_revision) else {
            return;
        };
        if self.editor.read(cx).has_in_flight() {
            // 完了時のIdleで再試行する。revisionは進めず変更を保持する。
            return;
        }
        self.workbench_revision = revision;
        let Some(shared) = view.workspace.clone() else {
            return;
        };
        let layout = client_state::ConversationViewState {
            workspace: None,
            ..view
        };
        // 適用したHostの表示をそのまま送り返さない。
        self.workbench_publish_signature = Some(workbench_publish_view(&layout));
        self.shell
            .update(cx, |shell, cx| shell.restore_view(layout, cx));
        self.sync_resource_tabs(cx);
        let worker = self.worker.clone();
        let _ = worker.submit(
            cx,
            move |client| client.restore_workbench(shared),
            |root, result, cx| {
                if let Ok(snapshot) = result {
                    root.apply_snapshot(&snapshot, cx);
                }
                // 反映中に届いた次の変更を、完了後すぐに適用する。
                root.apply_remote_workbench(cx);
            },
        );
    }

    /// 共有 view を Editor と WindowGroup にも反映する。
    ///
    /// Shell のタブ構成だけを更新すると、共有された active 文書が変わっても Editor の
    /// 本文が前の文書のまま残る。Editor と WindowGroup にも同じ snapshot を渡し、
    /// 選択中の文書と本文を一致させる。
    pub(super) fn apply_shared_snapshot(
        &mut self,
        snapshot: &ClientSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.apply_snapshot(snapshot, cx);
        self.group
            .update(cx, |group, cx| group.publish(snapshot.clone(), cx));
        self.editor.update(cx, |editor, cx| {
            editor.receive_shared_snapshot(snapshot, cx)
        });
        self.synchronize_group(cx);
    }
}
