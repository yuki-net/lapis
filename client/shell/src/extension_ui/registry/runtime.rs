use super::*;

impl FeatureRegistry {
    /// コンテンツ種別に対応する描画器を、宣言済みの全 View へ配線する。
    pub fn connect_renderer(
        &mut self,
        content_type: &str,
        renderer: SharedLifecycle,
    ) -> Vec<ViewId> {
        let views = self
            .provider_views
            .values()
            .flatten()
            .filter(|view| {
                self.declaration(view)
                    .is_some_and(|_| self.content_type(view) == Some(content_type))
            })
            .cloned()
            .collect::<Vec<_>>();
        for view in &views {
            self.lifecycles.insert(view.clone(), renderer.clone());
        }
        views
    }

    pub fn register_content_renderer(
        &mut self,
        content_type: impl Into<String>,
        renderer: SharedLifecycle,
    ) {
        self.content_renderers.insert(content_type.into(), renderer);
    }

    /// 追加された提供元の View へ、既に登録済みの描画器を接続する。
    pub fn reconnect_registered_renderers(&mut self) {
        let renderers = self
            .content_renderers
            .iter()
            .map(|(kind, renderer)| (kind.clone(), renderer.clone()))
            .collect::<Vec<_>>();
        for (kind, renderer) in renderers {
            self.connect_renderer(&kind, renderer);
        }
    }

    pub fn content_type(&self, view: &ViewId) -> Option<&str> {
        self.content_types.get(view).map(String::as_str)
    }

    /// 署名済み宣言から `UiContribution` の公開属性を更新する。
    pub fn set_view_presentation(
        &mut self,
        view: &ViewId,
        default_zone: ZonePosition,
        multiple_instances: bool,
        open_command: Option<CommandId>,
    ) {
        self.set_view_default_zone(view, default_zone);
        self.set_view_instance_policy(
            view,
            if multiple_instances {
                ToolInstancePolicy::Multiple
            } else {
                ToolInstancePolicy::Shared
            },
        );
        let _ = self.set_view_open_command(view.clone(), open_command);
    }

    pub fn provider_view_ids(&self) -> impl Iterator<Item = &ViewId> {
        self.provider_views.values().flatten()
    }

    pub fn can_create_view(&self, view: &ViewId, policy: ToolInstancePolicy) -> bool {
        if self.unavailable_views.contains(view)
            || self
                .content_types
                .get(view)
                .is_some_and(|content_type| !self.content_renderers.contains_key(content_type))
        {
            return false;
        }
        match policy {
            ToolInstancePolicy::Shared => {
                self.shared_views.contains_key(view) || self.lifecycles.contains_key(view)
            }
            ToolInstancePolicy::Multiple => self.lifecycles.contains_key(view),
        }
    }

    /// 提供元の現在の稼働状態を反映する。既存の個体は切断時に終了しない。
    pub fn set_view_available(&mut self, view: ViewId, available: bool) {
        if available {
            self.unavailable_views.remove(&view);
        } else {
            self.unavailable_views.insert(view);
        }
    }

    /// View の宣言。タブの追加方針や Resource 参照の宣言を Shell が読む。
    pub fn declaration(&self, view: &ViewId) -> Option<&UiContribution> {
        self.descriptors
            .values()
            .flat_map(|feature| &feature.contributions)
            .find(|contribution| contribution.view.as_ref() == Some(view))
    }

    pub fn lifecycle_views(&self) -> Vec<ViewId> {
        self.lifecycles.keys().cloned().collect()
    }

    pub fn lifecycle(&self, view: &ViewId) -> Option<&SharedLifecycle> {
        self.lifecycles.get(view)
    }

    /// 機能が現在持っている個体。Layout から消えた個体の解放に使う。
    pub fn view_instances(&self, view: &ViewId) -> Vec<ViewInstanceId> {
        self.instances
            .iter()
            .filter(|(_, (owner, _))| owner == view)
            .map(|(instance, _)| instance.clone())
            .collect()
    }

    /// 機能の購読を1回だけ始める。backend の通知は receiver を1度しか返さない。
    pub fn ensure_started(&mut self, view: &ViewId, notify: ViewNotifier, cx: &mut App) {
        if !self.started.insert(view.clone()) {
            return;
        }
        if let Some(lifecycle) = self.lifecycles.get_mut(view) {
            lifecycle.borrow_mut().start(notify, cx);
        }
    }

    pub fn ensure_view_instance(
        &mut self,
        view: &ViewId,
        instance: &ViewInstanceId,
        cx: &mut App,
    ) -> bool {
        if let Some((definition, _)) = self.instances.get(instance) {
            return definition == view;
        }
        if self.unavailable_views.contains(view)
            || self
                .content_types
                .get(view)
                .is_some_and(|content_type| !self.content_renderers.contains_key(content_type))
        {
            return false;
        }
        let policy = self
            .descriptors
            .values()
            .flat_map(|feature| &feature.contributions)
            .find(|contribution| contribution.view.as_ref() == Some(view))
            .map(|contribution| contribution.instance_policy);
        let entity = match policy {
            Some(ToolInstancePolicy::Multiple) => self
                .lifecycles
                .get(view)
                .and_then(|lifecycle| lifecycle.borrow_mut().create(instance, cx)),
            Some(ToolInstancePolicy::Shared) => {
                self.shared_views.get(view).cloned().or_else(|| {
                    self.lifecycles
                        .get(view)
                        .and_then(|lifecycle| lifecycle.borrow_mut().create(instance, cx))
                })
            }
            None => None,
        };
        let Some(entity) = entity else {
            return false;
        };
        self.instances
            .insert(instance.clone(), (view.clone(), entity));
        true
    }

    /// タブの表示状態と参照先 Resource を個体へ伝える。
    pub fn activate_instance(
        &mut self,
        view: &ViewId,
        instance: &ViewInstanceId,
        resource: Option<&str>,
        visible: bool,
        cx: &mut App,
    ) {
        if let Some(lifecycle) = self.lifecycles.get_mut(view) {
            lifecycle
                .borrow_mut()
                .activate(instance, resource, visible, cx);
        }
    }

    /// タブが Layout から消えた。個体を所有する機能から配線を外す。
    ///
    /// Resource の終了は行わない。Task 切替や Layout の置き換えでタブが消えただけの
    /// 場合に Session を止めないため、終了は明示的な close 経路だけが行う。
    pub fn release_instance(&mut self, view: &ViewId, instance: &ViewInstanceId, cx: &mut App) {
        if let Some(lifecycle) = self.lifecycles.get_mut(view) {
            lifecycle.borrow_mut().release(instance);
        }
        self.instances.remove(instance);
        let _ = cx;
    }

    pub fn deactivate_instance(&mut self, view: &ViewId, instance: &ViewInstanceId, cx: &mut App) {
        if let Some(lifecycle) = self.lifecycles.get_mut(view) {
            lifecycle.borrow_mut().deactivate(instance, cx);
        }
        self.instances.remove(instance);
    }

    /// 個体を所有する機能から Layout への要求を取り出す。
    pub fn take_view_requests(&mut self) -> Vec<(ViewId, ViewRequest)> {
        let mut requests = Vec::new();
        for (view, lifecycle) in &self.lifecycles {
            for request in lifecycle.borrow_mut().take_requests() {
                requests.push((view.clone(), request));
            }
        }
        requests
    }

    /// 外部の変更通知を受けた。個体を所有する機能へ再取得を促す。
    pub fn changed(&mut self, cx: &mut App) {
        for lifecycle in self.lifecycles.values() {
            lifecycle.borrow_mut().changed(cx);
        }
    }

    pub fn instance_view(&self, instance: &ViewInstanceId) -> Option<&AnyView> {
        self.instances.get(instance).map(|(_, entity)| entity)
    }

    pub fn close_view_instance(&mut self, instance: &ViewInstanceId) {
        // 表示Entityへの参照だけを解放する。Resourceの終了APIは呼ばない。
        self.instances.remove(instance);
    }

    pub fn set_visible_views(&mut self, views: impl IntoIterator<Item = ViewId>) {
        self.visible_views = views.into_iter().collect();
        self.recompute();
    }

    pub fn register(
        &mut self,
        descriptor: FeatureDescriptor,
    ) -> Result<(), FeatureRegistrationError> {
        if self.descriptors.contains_key(&descriptor.id) {
            return Err(FeatureRegistrationError::Duplicate(descriptor.id));
        }
        // 表示形式（テキスト / アイコン / 両方）を全機能で切り替えるため、
        // 登録時点でアイコン所持を必須にする。
        if descriptor
            .contributions
            .iter()
            .any(|contribution| contribution.icon.as_str().is_empty())
        {
            return Err(FeatureRegistrationError::MissingIcon(descriptor.id));
        }
        let is_core = descriptor.kind == FeatureKind::Core;
        self.states.insert(
            descriptor.id.clone(),
            FeatureState {
                installed: true,
                loaded: is_core,
                running: is_core,
            },
        );
        self.descriptors.insert(descriptor.id.clone(), descriptor);
        Ok(())
    }

    pub fn state(&self, id: &str) -> FeatureState {
        self.states
            .iter()
            .find_map(|(feature_id, state)| (feature_id.as_str() == id).then_some(*state))
            .unwrap_or_default()
    }

    pub fn descriptor(&self, id: &str) -> Option<&FeatureDescriptor> {
        self.descriptors
            .iter()
            .find_map(|(feature_id, descriptor)| (feature_id.as_str() == id).then_some(descriptor))
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.state(id).running
    }

    pub fn contributions(&self, slot: UiSlot) -> Vec<&UiContribution> {
        let mut contributions = self
            .descriptors
            .values()
            .flat_map(|descriptor| descriptor.contributions.iter())
            .filter(|contribution| {
                contribution.slot == slot
                    && contribution
                        .view
                        .as_ref()
                        .is_none_or(|view| !self.unavailable_views.contains(view))
            })
            .collect::<Vec<_>>();
        contributions.sort_by_key(|contribution| contribution.order);
        contributions
    }

    pub fn zone_contributions(&self, position: ZonePosition) -> Vec<&UiContribution> {
        let workspace_open = self.workspace_open;
        let capabilities = &self.capabilities;
        let mut contributions = self
            .descriptors
            .values()
            .flat_map(|descriptor| descriptor.contributions.iter())
            .filter(|contribution| {
                contribution.view.is_some()
                    && contribution.allowed_zones.contains(&position)
                    && is_visible(&contribution.visibility, workspace_open, capabilities)
            })
            .collect::<Vec<_>>();
        contributions.sort_by_key(|contribution| contribution.order);
        contributions
    }

    pub fn tool_contributions(&self, position: ZonePosition) -> Vec<&UiContribution> {
        self.zone_contributions(position)
            .into_iter()
            .filter(|contribution| {
                contribution.slot != UiSlot::SettingsPage && contribution.show_in_picker
            })
            .collect()
    }

    pub fn set_active_view(&mut self, slot: UiSlot, view: Option<ViewId>) {
        match view {
            Some(view) => {
                self.active_views.insert(slot, view);
            }
            None => {
                self.active_views.remove(&slot);
            }
        }
        self.recompute();
    }

    pub fn set_zone_active_view(&mut self, zone: ZonePosition, view: Option<ViewId>) {
        let slot = match zone {
            ZonePosition::Left => UiSlot::ToolDock,
            ZonePosition::Main => UiSlot::EditorDecoration,
            ZonePosition::Bottom => UiSlot::BottomDock,
            ZonePosition::Right => UiSlot::SideDock,
        };
        self.set_active_view(slot, view);
    }

    pub fn activate(&mut self, event: ActivationEvent) {
        match event {
            ActivationEvent::WorkspaceOpened => self.workspace_open = true,
            ActivationEvent::LanguageChanged(language) => self.active_language = language,
            ActivationEvent::WorkspaceCapabilityChanged(capability, enabled) => {
                if enabled {
                    self.capabilities.insert(capability);
                } else {
                    self.capabilities.remove(&capability);
                }
            }
            ActivationEvent::CommandInvoked(command) => {
                self.active_commands.insert(command);
            }
        }
        self.recompute();
    }

    pub fn deactivate_command(&mut self, command: &CommandId) {
        self.active_commands.remove(command);
        self.recompute();
    }

    pub fn set_command_active(&mut self, command: CommandId, active: bool) {
        if active {
            self.active_commands.insert(command);
        } else {
            self.active_commands.remove(&command);
        }
        self.recompute();
    }

    pub(super) fn recompute(&mut self) {
        for descriptor in self.descriptors.values() {
            let Some(state) = self.states.get_mut(&descriptor.id) else {
                continue;
            };
            if descriptor.kind == FeatureKind::Core {
                state.loaded = true;
                state.running = true;
                continue;
            }
            let should_run = descriptor
                .activation
                .iter()
                .any(|condition| match condition {
                    ActivationCondition::OnWorkspaceOpen => self.workspace_open,
                    ActivationCondition::OnLanguage(language) => {
                        self.active_language.as_ref() == Some(language)
                    }
                    ActivationCondition::OnCommand(command) => {
                        self.active_commands.contains(command)
                    }
                    ActivationCondition::OnView(view) => {
                        self.visible_views.contains(view)
                            || self.active_views.values().any(|active| active == view)
                    }
                    ActivationCondition::OnWorkspaceCapability(capability) => {
                        self.capabilities.contains(capability)
                    }
                });
            state.loaded |= should_run;
            state.running = should_run;
        }
    }
}
