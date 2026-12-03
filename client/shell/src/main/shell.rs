use super::*;

impl Shell {
    /// Creates a shell around supplied feature views and intercepts Escape to cancel tab drags.
    pub fn new(
        document_view: AnyView,
        views: HashMap<ViewId, AnyView>,
        mut feature_registry: FeatureRegistry,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Err(error) = crate::chrome::declaration::validate() {
            tracing::error!("組み込み chrome 宣言が不正です: {error}");
        }
        let shell = cx.entity().downgrade();
        // Escape は通常の key binding / Tool の action より先に取り消す。
        let drag_keys = cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key == "escape" {
                let _ = shell.update(cx, |shell, cx| {
                    if shell.custom_shortcut_picker.is_some() {
                        shell.custom_shortcut_picker = None;
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if shell.customize_open {
                        shell.customize_open = false;
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if shell.tab_drag.cancel() {
                        shell.drop_target = None;
                        shell.close_drag_preview(cx);
                        cx.stop_active_drag(window);
                        cx.stop_propagation();
                    }
                });
            }
        });
        let shell = cx.entity().downgrade();
        let execute = std::rc::Rc::new(move |command, window: &mut Window, cx: &mut App| {
            let _ = shell.update(cx, |shell, cx| shell.execute_command(command, window, cx));
        });
        let center = cx.new(|cx| client_ui_kit::notification::Center::new(execute, cx));
        feature_registry.register_shared_view(id::VIEW_NOTIFICATIONS.into(), center.clone().into());
        let notifications =
            cx.observe_global::<client_ui_kit::notification::Store>(|_, cx| cx.notify());
        for (view, entity) in views {
            feature_registry.register_shared_view(view, entity);
        }
        Self {
            shell: ShellState::default(),
            branch_picker: None,
            host: 0,
            group: None,
            detached: false,
            tab_drag: Default::default(),
            drag_preview: None,
            tab_context: None,
            tab_mutations_blocked: false,
            customize_open: false,
            customize_surface: protocol_types::extension_ui::ChromeSurface::TopBar,
            custom_shortcut_picker: None,
            tab_bounds: Default::default(),
            _drag_keys: drag_keys,
            _notifications: notifications,
            zone_panel_bounds: Default::default(),
            panel_bounds: Default::default(),
            zone_bounds: Default::default(),
            drop_target: None,
            dock_geometry: RefCell::new(None),
            session: ShellPresentation::default(),
            document_view,
            focus_handle: cx.focus_handle(),
            feature_registry,
            extension_view_titles: HashMap::new(),
            notification_center: center,
            locale: Localizer::bundled(),
            languages: protocol_types::language::LanguageRegistry::bundled(),
            scroll_states: ShellScrollStates::default(),
            status: String::new(),
            warning: String::new(),
        }
    }
    pub fn update_presentation(&mut self, presentation: ShellPresentation, cx: &mut Context<Self>) {
        self.session = presentation;
        self.shell.synchronize_documents(&self.session.documents);
        self.synchronize_view_instances(cx);
        if self.session.root.is_some() {
            self.feature_registry
                .activate(ActivationEvent::WorkspaceOpened);
        }
        let language = self
            .session
            .active_path()
            .and_then(|path| self.languages.detect_path(path));
        self.feature_registry
            .activate(ActivationEvent::LanguageChanged(language));
        self.refresh_feature_activation(cx);
        cx.notify();
    }
    pub fn t(&self, key: &str) -> String {
        self.locale
            .resolve(&protocol_types::localization::MessageId::new(key))
    }

    /// 個体を所有する機能へ、View 単位の操作を行う。
    ///
    /// Shell は Terminal などの型を知らないため、永続化やコンテキスト切替は
    /// この入口から View の所有者へ委ねる。
    pub fn with_lifecycle<R>(
        &self,
        view: &ViewId,
        f: impl FnOnce(&dyn crate::extension_ui::ViewLifecycle) -> R,
    ) -> Option<R> {
        let lifecycle = self.feature_registry.lifecycle(view)?;
        Some(f(&*lifecycle.borrow()))
    }

    /// タブの Resource を個体へ再適用する。復元したタブと実体を一致させる。
    pub fn bind_view_resources(&mut self, cx: &mut Context<Self>) {
        self.synchronize_view_instances(cx);
        self.refresh_feature_activation(cx);
    }

    /// 個体を所有する機能が持つ Resource の永続化用サマリー。
    pub fn persisted_view_resources(
        &self,
        view: &ViewId,
        cx: &gpui::App,
    ) -> Vec<protocol_types::extension_ui::PersistedResource> {
        self.with_lifecycle(view, |lifecycle| lifecycle.persisted_resources(cx))
            .unwrap_or_default()
    }

    /// 個体を所有する機能が持つ Resource の所有者。
    pub fn view_resource_owner(
        &self,
        view: &ViewId,
        cx: &gpui::App,
    ) -> Option<protocol_types::editor_core::ConversationId> {
        self.with_lifecycle(view, |lifecycle| lifecycle.resource_owner(cx))
            .flatten()
    }

    pub fn tool_close_requires_confirmation(&self, tab: &PanelTab, cx: &gpui::App) -> bool {
        // 復元や再接続が終わる前は Resource の稼働状態を判定できない。
        if tab.resource().is_some()
            && (self
                .feature_registry
                .instance_view(&tab.instance_id())
                .is_none()
                || tab
                    .view_id()
                    .is_none_or(|view| self.feature_registry.lifecycle(view).is_none()))
        {
            return true;
        }
        tab.view_id()
            .and_then(|view| {
                self.with_lifecycle(view, |lifecycle| {
                    lifecycle.requires_close_confirmation(&tab.instance_id(), cx)
                })
            })
            .unwrap_or(false)
    }

    pub fn running_work_requires_confirmation(&self, cx: &gpui::App) -> bool {
        self.shell
            .layout
            .placements()
            .iter()
            .any(|(tab, _)| self.tool_close_requires_confirmation(tab, cx))
    }
    pub(super) fn refresh_feature_activation(&mut self, cx: &mut Context<Self>) {
        self.synchronize_view_instances(cx);
        self.shell
            .synchronize_activation(&mut self.feature_registry);
    }
    pub(super) fn synchronize_view_instances(&mut self, cx: &mut Context<Self>) {
        for (tab, _) in self.shell.layout.placements() {
            if let PanelTab::Tool { view, instance, .. } = tab {
                // 個体を所有する機能は宣言から解決する。ここでは生成しない。
                if self
                    .feature_registry
                    .declaration(&view)
                    .is_some_and(|declaration| {
                        declaration.instance_policy
                            == protocol_types::extension_ui::ToolInstancePolicy::Multiple
                    })
                {
                    continue;
                }
                self.feature_registry
                    .ensure_view_instance(&view, &instance, cx);
            }
        }
        self.synchronize_owned_instances(cx);
    }
    /// 個体を所有する機能から、表示中タブの代表個体を引く。
    ///
    /// Terminal のようにタブごとに個体が異なる View は、代表として表示中の
    /// タブの所属を使う。Resource 固定の参照先は各タブ自身が保持する。
    pub fn first_active_tab_of(&self, view: &str) -> Option<PanelTab> {
        self.shell
            .layout
            .placements()
            .into_iter()
            .find(|(tab, _)| {
                tab.view_id()
                    .is_some_and(|candidate| candidate.as_str() == view)
            })
            .map(|(tab, _)| tab)
    }

    pub fn preview_visible(&self) -> bool {
        self.shell.layout.visible_panels().any(|panel| {
            matches!(
                panel.active.as_ref(),
                Some(PanelTab::Tool { view, .. }) if view.as_str() == id::VIEW_PREVIEW
            )
        })
    }

    pub fn view_state(&self) -> client_state::ConversationViewState {
        crate::view_state::capture_view_state(&self.shell)
    }

    pub fn restore_view(
        &mut self,
        view: client_state::ConversationViewState,
        cx: &mut Context<Self>,
    ) {
        crate::view_state::apply_view_state(
            view,
            &mut self.shell,
            &self.session.documents,
            &self.feature_registry,
        );
        self.synchronize_view_instances(cx);
        self.refresh_feature_activation(cx);
        cx.notify();
    }
    pub fn set_status(&mut self, status: String, cx: &mut Context<Self>) {
        self.status = status;
        cx.notify();
    }
    /// 通常の status と独立した警告を設定する。空文字列で解除する。
    pub fn set_warning(&mut self, warning: String, cx: &mut Context<Self>) {
        if self.warning == warning {
            return;
        }
        self.warning = warning;
        cx.notify();
    }
    pub fn set_locale(
        &mut self,
        locale: protocol_types::localization::LocaleId,
        cx: &mut Context<Self>,
    ) {
        let _ = self.locale.set_active(&locale);
        self.notification_center
            .update(cx, |center, cx| center.set_locale(&locale, cx));
        cx.notify();
    }
    /// 新規 View の生成だけを制御する。既存のタブは一時切断で終了しない。
    pub fn set_view_available(&mut self, view: ViewId, available: bool, cx: &mut Context<Self>) {
        self.feature_registry.set_view_available(view, available);
        self.synchronize_view_instances(cx);
        cx.notify();
    }

    /// View の登録名だけを差し替え、タブ個体と接続中の Resource を維持する。
    pub fn can_rekey_extension_view(&self, old: &ViewId, new: &ViewId) -> bool {
        self.feature_registry.can_rekey_view(old, new)
    }
    pub fn rekey_extension_view(
        &mut self,
        old: &ViewId,
        new: &ViewId,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.feature_registry.rekey_view(old, new) {
            return false;
        }
        let tabs = self
            .shell
            .layout
            .placements()
            .into_iter()
            .map(|(tab, _)| tab)
            .filter(|tab| tab.view_id() == Some(old))
            .collect::<Vec<_>>();
        for tab in tabs {
            self.shell
                .layout
                .rebind_tab(&tab, tab.with_view(new.clone()));
        }
        if let Some(value) = self.extension_view_titles.remove(old) {
            self.extension_view_titles.insert(new.clone(), value);
        }
        if self.shell.hidden_view_types.remove(old) {
            self.shell.hidden_view_types.insert(new.clone());
        }
        self.shell.unregistered_view_types.remove(old);
        self.shell.unregistered_view_types.remove(new);
        self.synchronize_view_instances(cx);
        self.refresh_feature_activation(cx);
        cx.notify();
        true
    }
    /// 拡張の表示だけを隠す。Layout の保存値と他の非表示条件は変えない。
    pub fn set_view_hidden(&mut self, view: ViewId, hidden: bool, cx: &mut Context<Self>) {
        let changed = if hidden {
            self.shell.hidden_view_types.insert(view)
        } else {
            self.shell.hidden_view_types.remove(&view)
        };
        if changed {
            self.synchronize_view_instances(cx);
            self.refresh_feature_activation(cx);
            cx.notify();
        }
    }
    /// View の表示名は提供元の翻訳を使い、選択言語の変更時にも解決し直す。
    pub fn set_extension_view_title(
        &mut self,
        view: ViewId,
        snapshot: client_state::ExtensionContributionSnapshot,
        owner: String,
        title: protocol_types::localization::MessageId,
        cx: &mut Context<Self>,
    ) {
        self.extension_view_titles
            .insert(view, (snapshot, owner, title));
        cx.notify();
    }

    pub fn set_extension_view_command(
        &mut self,
        view: ViewId,
        command: Option<protocol_types::extension_ui::CommandId>,
        default_zone: ZonePosition,
        multiple_instances: bool,
        cx: &mut Context<Self>,
    ) {
        self.feature_registry
            .set_view_default_zone(&view, default_zone);
        self.feature_registry.set_view_instance_policy(
            &view,
            if multiple_instances {
                protocol_types::extension_ui::ToolInstancePolicy::Multiple
            } else {
                protocol_types::extension_ui::ToolInstancePolicy::Shared
            },
        );
        if !self.feature_registry.set_view_open_command(view, command) {
            tracing::warn!("拡張の View コマンドが重複しています");
        }
        cx.notify();
    }

    pub(super) fn contribution_title(
        &self,
        contribution: &protocol_types::extension_ui::UiContribution,
    ) -> String {
        contribution
            .view
            .as_ref()
            .and_then(|view| self.extension_view_titles.get(view))
            .map(|(snapshot, owner, title)| {
                snapshot.resolve_text(owner, self.locale.active(), title)
            })
            .unwrap_or_else(|| self.locale.resolve(&contribution.title))
    }

    pub fn command_search_provider(
        &self,
        shortcut: impl Fn(&protocol_types::extension_ui::CommandId) -> String,
    ) -> crate::command_search::CommandSearchProvider {
        crate::command_search::CommandSearchProvider::from_registry(
            &self.feature_registry,
            &self.locale,
            shortcut,
            |contribution| self.contribution_title(contribution),
        )
    }
    pub fn set_locale_packs(
        &mut self,
        packs: &[protocol_types::localization::LocalePack],
        locale: &protocol_types::localization::LocaleId,
        cx: &mut Context<Self>,
    ) {
        let _ = self.locale.replace_external(packs);
        let _ = self.locale.set_active(locale);
        self.notification_center
            .update(cx, |center, cx| center.set_locale_packs(packs, locale, cx));
        cx.notify();
    }
    pub fn request_document_close(
        &mut self,
        id: protocol_types::editor_core::DocumentId,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(UiCommand::CloseDocument(id));
    }
    pub fn open_recent_workspace(
        &mut self,
        root: std::path::PathBuf,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.emit(UiCommand::OpenRecent(root));
    }
    pub fn open_new_window(&mut self, cx: &mut Context<Self>) {
        cx.emit(UiCommand::NewWindow);
    }
    pub fn toggle_devtool_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(debug_assertions, not(target_family = "wasm")))]
        {
            let _ = crate::toggle_devtools(window, cx);
        }
        #[cfg(all(debug_assertions, target_family = "wasm"))]
        window.toggle_inspector(cx);
        let _ = (window, cx);
    }
    pub fn open_quick_search(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(UiCommand::QuickSearch);
    }
    pub fn dismiss(&mut self, _: &Dismiss, _: &mut Window, cx: &mut Context<Self>) {
        self.shell.command_palette_open = false;
        self.tab_context = None;
        self.shell.tool_picker = None;
        self.shell.header_menu_open = false;
        self.shell.workspace_menu_open = false;
        self.shell.settings_menu_open = false;
        self.customize_open = false;
        self.custom_shortcut_picker = None;
        cx.notify();
    }
}
