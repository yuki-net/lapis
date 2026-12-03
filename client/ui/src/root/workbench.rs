use super::*;
use crate::client_adapter::PersistedView;
use crate::commands::UiCommand;
use crate::features::id;
use crate::workbench::{ViewInstanceKey, ViewScope};
use gpui::{Context, Window};
use protocol_types::extension_ui::ViewId;

/// 保存された Resource のうち Terminal 種別のものだけをサマリーへ戻す。
///
/// 他機能の Resource は中身を解釈せずに飛ばす。Terminal 種別の payload を読めない
/// ときだけエラーを返し、種別と破損を取り違えない。
pub(super) fn terminal_summaries(
    resources: Vec<protocol_types::extension_ui::PersistedResource>,
) -> Result<Vec<client_terminal_state::RestoredTerminal>, String> {
    let kind = crate::features::terminal::PERSISTED_RESOURCE_KIND;
    let mut summaries = Vec::new();
    for resource in resources {
        if resource.kind != kind {
            continue;
        }
        summaries.push(
            resource
                .decode(kind)
                .ok_or_else(|| "Terminal の保存データを復元できません".to_owned())?,
        );
    }
    Ok(summaries)
}

impl DesktopRoot {
    /// 外部 Resource を参照するタブを開く。Resource の意味は View の宣言が決める。
    pub(super) fn activate_view_resource(
        &mut self,
        view: ViewId,
        resource: String,
        cx: &mut Context<Self>,
    ) {
        self.shell.update(cx, |shell, cx| {
            shell.open_resource_tab(view.clone(), resource, cx)
        });
        self.sync_resource_tabs(cx);
        cx.notify();
    }

    /// Resource Manager パネルの表示状態を Feature へ伝える。非表示の間は取得を止める。
    pub(super) fn sync_resource_manager_visibility(&mut self, cx: &mut Context<Self>) {
        let visible = self
            .shell
            .read(cx)
            .shell
            .view_visible_in_layout(id::VIEW_RESOURCES);
        self.resources
            .update(cx, |resources, cx| resources.set_visible(visible, cx));
    }

    /// 復元したLayoutのタブと実体を一致させ、表示中のタブへ自動起動を促す。
    ///
    /// 参照先 Resource はタブ自身が保持するため、ここで別のタブへ付け替えない。
    /// 一致させるのは Layout 上のタブと実体だけ。View の種類には依存しない。
    pub(super) fn sync_resource_tabs(&mut self, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.bind_view_resources(cx));
    }

    pub(super) fn dispatch_workbench_command(
        &mut self,
        command: UiCommand,
        cx: &mut Context<Self>,
    ) {
        if let UiCommand::SetViewBinding { view, scope } = command {
            self.set_view_binding(view, scope, cx);
        }
    }

    /// View所属の変更は表示状態だけに限定し、Host Resourceの終了・複製を行いません。
    pub(super) fn set_view_binding(
        &mut self,
        view: ViewInstanceKey,
        scope: ViewScope,
        cx: &mut Context<Self>,
    ) {
        let key = view.clone();
        if !self
            .shell
            .read(cx)
            .shell
            .layout
            .placements()
            .iter()
            .any(|(tab, _)| tab.stable_view_key() == view.as_str())
        {
            self.set_status("表示対象のViewがありません".into(), cx);
            return;
        }
        if let ViewScope::Resource(resource) = &scope {
            // 外部 Resource を参照するタブだけが Resource 固定参照を持つ。個体IDは
            // タブごとに異なるため、種別はタブの View ではなく Resource の有無で判定する。
            let resource_tab = self
                .shell
                .read(cx)
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| tab.stable_view_key() == view.as_str())
                .map(|(tab, _)| tab)
                .is_some_and(|tab| tab.resource().is_some());
            let supported = resource_tab
                && (self
                    .terminal
                    .borrow()
                    .entities()
                    .iter()
                    .flat_map(|tab| tab.read(cx).summaries())
                    .any(|terminal| terminal.id.as_str() == resource)
                    || self.conversation.read(cx).records.iter().any(|record| {
                        record.terminals.iter().any(|terminal| {
                            terminal
                                .id
                                .as_ref()
                                .is_some_and(|id| id.as_str() == resource)
                        })
                    }));
            if !supported {
                self.set_status("このViewのResource固定参照には対応していません".into(), cx);
                return;
            }
        }
        self.workbench.bind_view(view, scope);
        debug_assert!(self.workbench.view_scope(&key).is_some());
        self.synchronize_group(cx);
        self.schedule_persist(cx);
        cx.notify();
    }

    /// 外部 Resource を所有する機能の永続化用サマリー。全タブが同じコンテキストを共有する。
    fn terminal_owner_for_persistence(
        &self,
        cx: &gpui::App,
    ) -> Option<protocol_types::editor_core::ConversationId> {
        self.shell
            .read(cx)
            .view_resource_owner(&self.terminal_view, cx)
    }

    /// 外部 Resource の永続化用サマリー。Resource の意味は所有する機能が決める。
    ///
    /// 保存済み Terminal の payload を読めないときは `None` を返す。呼び出し側は
    /// 空の一覧を保存せず、保存済みの値をそのまま残す。
    fn terminal_persistence_summaries(
        &self,
        cx: &gpui::App,
    ) -> Option<Vec<client_terminal_state::RestoredTerminal>> {
        // Shell は Resource の意味を知らない。Terminal の種別だけを自分で読み戻す。
        let resources = self
            .shell
            .read(cx)
            .persisted_view_resources(&self.terminal_view, cx);
        match terminal_summaries(resources) {
            Ok(summaries) => {
                self.persist_resource_error.replace(None);
                Some(summaries)
            }
            Err(error) => {
                // 同じ破損を保存のたびに通知しない。直れば次回の成功で消える。
                let message = format!("保存済みTerminalを読み戻せません: {error}");
                let previous = self.persist_resource_error.replace(Some(message.clone()));
                if previous.as_deref() != Some(message.as_str()) {
                    tracing::warn!(%message);
                }
                None
            }
        }
    }

    /// Captures this root's editor, layout, terminal, and draft state for later persistence.
    pub(crate) fn persisted_view(&self, cx: &gpui::App) -> PersistedView {
        let mut layout = self.shell.read(cx).view_state();
        self.workbench.persisted_view(&mut layout);
        // 保存に必要なのは id / cwd / status / columns / rows だけ。
        // 画面全体の snapshot を UI thread で複製しない。
        // 読み戻せない Terminal があるときは None のまま渡し、保存済みの値を上書きしない。
        let terminals = self.terminal_persistence_summaries(cx);
        PersistedView {
            document: self.editor.read(cx).view_state(),
            layout,
            terminals,
            terminal_owner: self.terminal_owner_for_persistence(cx),
            input: self
                .editor
                .read(cx)
                .document_id()
                .map(|_| self.editor.read(cx).document().content_for_save()),
        }
    }

    /// Starts closing this root's entire group and returns false to defer native window removal.
    pub(super) fn request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.close_hosts(crate::shell::window_group::ROOT_HOST, None, window, cx);
        false
    }

    /// Debounces persistence by 500 milliseconds when document versions, editor view, or layout change.
    /// Skips the write while closing; asynchronous persistence errors become status messages.
    pub(crate) fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        let mut layout = self.shell.read(cx).view_state();
        self.workbench.persisted_view(&mut layout);
        // 表示の反映は500msの保存debounceから分離し、変更があれば同じフレームで通知する。
        let workbench = workbench_publish_view(&layout);
        if self.workbench_publish_signature.as_ref() != Some(&workbench)
            && !self.group.read(cx).closing
            && !self.group.read(cx).synchronization_required
        {
            self.workbench_publish_signature = Some(workbench.clone());
            let published = self.worker.submit(
                cx,
                move |client| client.publish_workbench(workbench),
                |root, result, _| {
                    if let Err(error) = result {
                        root.workbench_publish_signature = None;
                        eprintln!("WorkbenchをHostへ通知できません: {error}");
                    }
                },
            );
            if published.is_err() {
                self.workbench_publish_signature = None;
            }
        }
        let versions = self
            .group
            .read(cx)
            .latest
            .as_ref()
            .map(|snapshot| {
                snapshot
                    .documents
                    .iter()
                    .map(|cache| {
                        (
                            cache.id.clone(),
                            cache.document.revision(),
                            cache.document.is_dirty(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.schedule_session_view_publish(cx);
        let owner = self.terminal_owner_for_persistence(cx);
        let summaries = if owner.is_some() {
            self.terminal_persistence_summaries(cx)
        } else {
            Some(Vec::new())
        };
        let chrome_layout = self.shell.read(cx).shell.chrome.layout().clone();
        let signature = (
            versions,
            self.editor.read(cx).view_state(),
            layout,
            owner,
            summaries,
            chrome_layout.clone(),
        );
        if self.persist_signature.as_ref() == Some(&signature) {
            return;
        }
        self.persist_signature = Some(signature);
        if self.chrome_layout_restored
            && let Some(cache) = self.declaration_cache.clone()
        {
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = cache.store_chrome_layout(&chrome_layout) {
                        tracing::warn!(target: "snowfairy::chrome", "バー配置を保存できません: {error}");
                    }
                })
                .detach();
        }
        self.persist_task = Some(cx.spawn(async move |this, cx| {
            crate::timer::Timer::after(std::time::Duration::from_millis(500)).await;
            let _ = this.update(cx, |root, cx| {
                if root.group.read(cx).closing
                    || root.group.read(cx).synchronization_required
                    || root.editor.read(cx).has_in_flight()
                {
                    // 指紋はデバウンス用であり、見送った書き込みは再同期後に再試行できるようにする。
                    root.persist_signature = None;
                    return;
                }
                let view = root.persisted_view(cx);
                let _ = root.worker.submit(
                    cx,
                    move |client| {
                        client
                            .edit_chain
                            .apply(client.edit_chain.epoch(), || Ok(()))?;
                        client.persist_view(view)
                    },
                    |root, result, cx| {
                        if let Err(error) = result {
                            let title = root.shell.read(cx).t("notification.error.persistence");
                            client_ui_kit::notification::publish_error(
                                cx,
                                "workspace.persistence_failed",
                                &title,
                                error,
                            );
                        }
                    },
                );
            });
        }));
    }
}
