use super::*;

impl FeatureRegistry {
    /// 保存済みの旧 View ID を現在登録されている ID に解決する。
    pub fn resolve_view(&self, view: &ViewId) -> ViewId {
        self.view_aliases
            .get(view)
            .cloned()
            .unwrap_or_else(|| view.clone())
    }

    /// 描画器の登録名を宣言 ID に移し、既存の Entity と個体 ID を維持する。
    pub fn can_rekey_view(&self, old: &ViewId, new: &ViewId) -> bool {
        self.declaration(old).is_some()
            && (old == new
                || (self.declaration(new).is_none()
                    && !self.lifecycles.contains_key(new)
                    && !self.shared_views.contains_key(new)
                    && self.view_aliases.get(new).is_none_or(|owner| owner == old)))
    }
    pub fn rekey_view(&mut self, old: &ViewId, new: &ViewId) -> bool {
        if !self.can_rekey_view(old, new) {
            return false;
        }
        if old == new {
            return true;
        }
        for descriptor in self.descriptors.values_mut() {
            for contribution in &mut descriptor.contributions {
                if contribution.view.as_ref() == Some(old) {
                    contribution.view = Some(new.clone());
                }
            }
            for activation in &mut descriptor.activation {
                if let ActivationCondition::OnView(view) = activation
                    && view == old
                {
                    *view = new.clone();
                }
            }
        }
        if let Some(value) = self.lifecycles.remove(old) {
            self.lifecycles.insert(new.clone(), value);
        }
        if let Some(value) = self.shared_views.remove(old) {
            self.shared_views.insert(new.clone(), value);
        }
        if let Some(value) = self.view_open_commands.remove(old) {
            self.view_open_commands.insert(new.clone(), value);
        }
        if self.started.remove(old) {
            self.started.insert(new.clone());
        }
        if self.unavailable_views.remove(old) {
            self.unavailable_views.insert(new.clone());
        }
        if self.visible_views.remove(old) {
            self.visible_views.insert(new.clone());
        }
        for value in self.active_views.values_mut() {
            if value == old {
                *value = new.clone();
            }
        }
        for (owner, _) in self.instances.values_mut() {
            if owner == old {
                *owner = new.clone();
            }
        }
        for value in self.view_aliases.values_mut() {
            if value == old {
                *value = new.clone();
            }
        }
        self.view_aliases.remove(new);
        self.view_aliases.insert(old.clone(), new.clone());
        self.recompute();
        true
    }
    pub fn set_view_default_zone(&mut self, view: &ViewId, zone: ZonePosition) {
        if let Some(contribution) = self
            .descriptors
            .values_mut()
            .flat_map(|feature| &mut feature.contributions)
            .find(|contribution| contribution.view.as_ref() == Some(view))
        {
            contribution.default_zone = Some(zone);
        }
    }

    pub fn set_view_instance_policy(&mut self, view: &ViewId, policy: ToolInstancePolicy) {
        if let Some(contribution) = self
            .descriptors
            .values_mut()
            .flat_map(|feature| &mut feature.contributions)
            .find(|contribution| contribution.view.as_ref() == Some(view))
        {
            contribution.instance_policy = policy;
        }
    }

    /// View を開く公開コマンドを、その描画器が登録された View に結び付ける。
    pub fn set_view_open_command(&mut self, view: ViewId, command: Option<CommandId>) -> bool {
        if let Some(command) = command.as_ref() {
            let conflicts = self
                .descriptors
                .values()
                .flat_map(|feature| &feature.contributions)
                .any(|contribution| contribution.command.as_ref() == Some(command))
                || self
                    .view_open_commands
                    .iter()
                    .any(|(other, existing)| *other != view && existing == command);
            if conflicts {
                self.view_open_commands.remove(&view);
                return false;
            }
        }
        if let Some(command) = command {
            self.view_open_commands.insert(view, command);
        } else {
            self.view_open_commands.remove(&view);
        }
        true
    }

    pub fn view_open_commands(&self) -> Vec<(&ViewId, &CommandId)> {
        let mut commands = self
            .view_open_commands
            .iter()
            .filter(|(view, _)| {
                self.declaration(view).is_some_and(|declaration| {
                    self.can_create_view(view, declaration.instance_policy)
                })
            })
            .collect::<Vec<_>>();
        commands.sort_by(|a, b| a.1.as_str().cmp(b.1.as_str()));
        commands
    }

    pub fn view_for_open_command(&self, command: &CommandId) -> Option<ViewId> {
        self.view_open_commands()
            .into_iter()
            .find_map(|(view, candidate)| (candidate == command).then(|| view.clone()))
    }
    pub fn register_shared_view(&mut self, view: ViewId, entity: AnyView) {
        self.shared_views.insert(view, entity);
    }

    /// 個体を所有する機能の実体を登録する。Multiple はこの実体が作る Entity だけで描画する。
    pub fn register_view_lifecycle(
        &mut self,
        view: ViewId,
        lifecycle: Rc<RefCell<dyn ViewLifecycle>>,
    ) {
        self.lifecycles.insert(view, lifecycle);
    }

    /// 署名済み宣言を提供元単位で登録する。同じ提供元の旧宣言を置換する。
    pub fn register_provider(
        &mut self,
        provider: &str,
        views: impl IntoIterator<Item = (ContributedView, UiContribution)>,
    ) -> Result<(), FeatureRegistrationError> {
        self.remove_provider(provider);
        let mut views = views.into_iter();
        let first = views.next();
        if first.is_none() {
            self.provider_views.insert(provider.to_owned(), Vec::new());
            return Ok(());
        }
        let mut descriptor = FeatureDescriptor::core(format!("extension.{provider}"));
        let mut view_ids = Vec::new();
        for (view, contribution) in first.into_iter().chain(views) {
            let id = ViewId::new(view.id);
            self.content_types.insert(id.clone(), view.content_type);
            view_ids.push(id);
            descriptor = descriptor.contributes(contribution);
        }
        self.register(descriptor)?;
        self.provider_views.insert(provider.to_owned(), view_ids);
        Ok(())
    }

    /// 提供元の宣言を除去する。タブと個体は残し、表示可否だけを再評価する。
    pub fn remove_provider(&mut self, provider: &str) -> Vec<ViewId> {
        let Some(views) = self.provider_views.remove(provider) else {
            return Vec::new();
        };
        for view in &views {
            self.view_open_commands.remove(view);
            self.unavailable_views.remove(view);
            self.lifecycles.remove(view);
            self.started.remove(view);
            self.content_types.remove(view);
        }
        self.descriptors
            .remove(&FeatureId::new(format!("extension.{provider}")));
        self.states
            .remove(&FeatureId::new(format!("extension.{provider}")));
        self.recompute();
        views
    }

    /// 現在の目録にある提供元を、現在稼働中の公開状態として反映する。
    ///
    /// 目録に存在するが稼働していない提供元は、セッションと描画器を保持した
    /// まま公開面から隠す。目録から消えた提供元だけを宣言ごと除去する。
    pub fn sync_provider_availability(
        &mut self,
        live: impl IntoIterator<Item = String>,
        catalog: impl IntoIterator<Item = String>,
    ) -> Vec<ViewId> {
        let live = live.into_iter().collect::<BTreeSet<_>>();
        let catalog = catalog.into_iter().collect::<BTreeSet<_>>();
        let unavailable = self
            .provider_views
            .iter()
            .filter(|(provider, _)| catalog.contains(*provider) && !live.contains(*provider))
            .flat_map(|(_, views)| views.iter().cloned())
            .collect::<Vec<_>>();
        for view in &unavailable {
            self.set_view_available(view.clone(), false);
        }
        self.provider_views
            .keys()
            .filter(|provider| !catalog.contains(*provider))
            .cloned()
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|provider| self.remove_provider(&provider))
            .collect()
    }

    ///
    /// 既に登録済みの View は再利用し、描画器の登録を失わない。無効化された
    /// 提供元だけを除去し、同じ `content_type` を持つ別提供元は残す。
    pub fn sync_providers(
        &mut self,
        declarations: impl IntoIterator<Item = (String, Vec<(ContributedView, UiContribution)>)>,
    ) -> Result<Vec<ViewId>, FeatureRegistrationError> {
        let declarations = declarations.into_iter().collect::<Vec<_>>();
        let active = declarations
            .iter()
            .map(|(provider, _)| provider.as_str())
            .collect::<BTreeSet<_>>();
        let stale = self
            .provider_views
            .keys()
            .filter(|provider| !active.contains(provider.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        let mut removed = Vec::new();
        for provider in stale {
            removed.extend(self.remove_provider(&provider));
        }
        for (provider, views) in declarations {
            let next_views = views
                .iter()
                .map(|(view, _)| ViewId::new(view.id.clone()))
                .collect::<Vec<_>>();
            if self.provider_views.get(&provider) == Some(&next_views) {
                continue;
            }
            self.register_provider(&provider, views)?;
        }
        self.reconnect_registered_renderers();
        Ok(removed)
    }
}
