use super::*;

impl SettingsModel {
    /// 拡張を有効にしたときに定義を登録し、既存の保存値も検証する。
    pub fn register_extension_settings(
        &self,
        owner: &str,
        definitions: Vec<ExtensionSettingDefinition>,
    ) -> Result<(), SettingsError> {
        let _writer = self.writer.lock().unwrap();
        {
            let mut inner = self.inner.lock().unwrap();
            let mut extensions = inner.extensions.clone();
            extensions.register(owner, definitions)?;
            for (key, definition) in extensions.definitions() {
                if inner.contribution_catalogs.values().any(|catalog| {
                    catalog
                        .definition(key)
                        .is_some_and(|existing| existing != definition)
                }) {
                    return Err(SettingsError::new(format!(
                        "Host 間で拡張設定の定義が競合しています: {key}"
                    )));
                }
            }
            if extensions.definitions().any(|(key, _)| {
                self.catalog
                    .settings()
                    .iter()
                    .any(|definition| definition.key.as_str() == key)
            }) {
                return Err(SettingsError::new(
                    "拡張設定が既存の設定キーと重複しています",
                ));
            }
            for stored in inner.owners.values() {
                stored
                    .document
                    .validate_with_extensions(self.catalog, &extensions, true)?;
            }
            inner.extensions = extensions;
        }
        self.publish();
        Ok(())
    }

    /// 定義と表示だけを除き、各スコープの保存値は削除しない。
    pub fn unregister_extension_settings(&self, owner: &str) -> bool {
        let _writer = self.writer.lock().unwrap();
        let removed = self.inner.lock().unwrap().extensions.unregister(owner);
        if removed {
            self.publish();
        }
        removed
    }

    /// 現在有効な拡張設定の定義。呼び出し側はスナップショットを得る。
    pub fn extension_settings(&self) -> ExtensionSettingsCatalog {
        self.inner.lock().unwrap().extensions.clone()
    }

    /// 接続ごとの定義を保存済み文書に照らす。既存 state は変更しない。
    pub(crate) fn new_contribution_source(&self) -> u64 {
        let mut inner = self.inner.lock().unwrap();
        let id = inner.next_contribution_source;
        inner.next_contribution_source = id.checked_add(1).expect("contribution source overflow");
        id
    }

    pub(crate) fn remove_contribution_source(&self, id: u64) {
        let _writer = self.writer.lock().unwrap();
        self.inner.lock().unwrap().contribution_catalogs.remove(&id);
    }

    pub(crate) fn with_validated_extension_catalog<T>(
        &self,
        source: u64,
        extensions: &ExtensionSettingsCatalog,
        commit: impl FnOnce() -> T,
    ) -> Result<T, SettingsError> {
        let _writer = self.writer.lock().unwrap();
        {
            let mut inner = self.inner.lock().unwrap();
            for (key, definition) in extensions.definitions() {
                if self
                    .catalog
                    .settings()
                    .iter()
                    .any(|existing| existing.key.as_str() == key)
                {
                    return Err(SettingsError::new(format!(
                        "拡張設定が既存の設定キーと重複しています: {key}"
                    )));
                }
                if inner
                    .extensions
                    .definition(key)
                    .is_some_and(|existing| existing != definition)
                {
                    return Err(SettingsError::new(format!(
                        "既存の拡張設定と定義が競合しています: {key}"
                    )));
                }
            }
            for (other_id, other) in &inner.contribution_catalogs {
                if *other_id == source {
                    continue;
                }
                for (key, definition) in extensions.definitions() {
                    if other
                        .definition(key)
                        .is_some_and(|existing| existing != definition)
                    {
                        return Err(SettingsError::new(format!(
                            "Host 間で拡張設定の定義が競合しています: {key}"
                        )));
                    }
                }
            }
            for owner in inner.owners.values() {
                owner
                    .document
                    .validate_with_extensions(self.catalog, extensions, true)?;
            }
            inner
                .contribution_catalogs
                .insert(source, extensions.clone());
        }
        Ok(commit())
    }

    /// 接続の宣言で解決し、他の Host の宣言に触れない。
    pub(crate) fn resolved_with_extension_catalog(
        &self,
        extensions: &ExtensionSettingsCatalog,
    ) -> ResolvedSettings {
        let inner = self.inner.lock().unwrap();
        let documents = inner
            .owners
            .values()
            .map(|owner| &owner.document)
            .collect::<Vec<_>>();
        ResolvedSettings::resolve_with_extensions(
            &inner.context,
            self.catalog,
            extensions,
            &documents,
        )
    }

    /// 接続に固定された定義でスコープと値を検証し、既存の repository へ保存する。
    pub(crate) fn update_with_extension_catalog(
        &self,
        extensions: &ExtensionSettingsCatalog,
        scope: SettingsScope,
        values: &[(&str, Option<SettingValue>)],
    ) -> Result<(), SettingsError> {
        let _writer = self.writer.lock().unwrap();
        if !self.inner.lock().unwrap().context.contains(&scope) {
            return Err(SettingsError::new(
                "現在の接続で利用できない設定スコープです",
            ));
        }
        for (key, value) in values {
            let definition = extensions
                .definition(key)
                .ok_or_else(|| SettingsError::new(format!("未登録の拡張設定: {key}")))?;
            if !definition.allows_scope(&scope)
                || value
                    .as_ref()
                    .is_some_and(|value| !definition.accepts(value))
            {
                return Err(SettingsError::new(format!(
                    "拡張設定の値またはスコープが不正です: {key}"
                )));
            }
        }
        self.persist_updates(scope, values)
    }

    /// スコープの保存先を登録し、保存済みの値を読み込む。
    pub fn attach(
        &self,
        scope: SettingsScope,
        repository: Arc<dyn SettingsRepository>,
    ) -> Result<(), SettingsError> {
        let _writer = self.writer.lock().unwrap();
        let document = repository.load()?;
        if document.scope() != &scope {
            return Err(SettingsError::new(format!(
                "保存された設定のスコープが一致しません: {:?}",
                document.scope()
            )));
        }
        document.validate_with_extensions(
            self.catalog,
            &self.inner.lock().unwrap().extensions,
            true,
        )?;
        self.inner.lock().unwrap().owners.insert(
            scope,
            Owner {
                repository,
                document,
            },
        );
        self.publish();
        Ok(())
    }

    pub fn scopes(&self) -> Vec<SettingsScope> {
        self.inner.lock().unwrap().owners.keys().cloned().collect()
    }

    /// 保存済みの文書。保存前の表示に使う。
    pub fn document(&self, scope: &SettingsScope) -> Option<SettingsDocument> {
        self.inner
            .lock()
            .unwrap()
            .owners
            .get(scope)
            .map(|owner| owner.document.clone())
    }

    pub fn resolved(&self) -> ResolvedSettings {
        let inner = self.inner.lock().unwrap();
        let documents = inner
            .owners
            .values()
            .map(|owner| &owner.document)
            .collect::<Vec<_>>();
        ResolvedSettings::resolve_with_extensions(
            &inner.context,
            self.catalog,
            &inner.extensions,
            &documents,
        )
    }

    /// 値を保存する。保存に失敗した場合は state を変えない。
    pub fn set(
        &self,
        scope: SettingsScope,
        key: SettingKey,
        value: SettingValue,
    ) -> Result<(), SettingsError> {
        self.apply(scope, key, Some(value))
    }

    pub fn clear(&self, scope: SettingsScope, key: SettingKey) -> Result<(), SettingsError> {
        self.apply(scope, key, None)
    }

    fn apply(
        &self,
        scope: SettingsScope,
        key: SettingKey,
        value: Option<SettingValue>,
    ) -> Result<(), SettingsError> {
        self.update(scope, &[(key, value)])
    }

    /// 複数の設定を1回の保存でまとめて更新する。`None` は既定値へ戻す。
    pub fn update(
        &self,
        scope: SettingsScope,
        values: &[(SettingKey, Option<SettingValue>)],
    ) -> Result<(), SettingsError> {
        for (key, value) in values {
            let definition = self.catalog.definition(*key).ok_or_else(|| {
                SettingsError::new(format!("未知の設定キーです: {}", key.as_str()))
            })?;
            if !definition.allows_scope(&scope) {
                return Err(SettingsError::new(format!(
                    "このスコープでは保存できない設定です: {}",
                    key.as_str()
                )));
            }
            if let Some(value) = value
                && !definition.accepts(value)
            {
                return Err(SettingsError::new(format!(
                    "設定値が定義と一致しません: {}",
                    key.as_str()
                )));
            }
        }

        let _writer = self.writer.lock().unwrap();
        let entries = values
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect::<Vec<_>>();
        self.persist_updates(scope, &entries)
    }

    pub fn update_extension(
        &self,
        scope: SettingsScope,
        values: &[(&str, Option<SettingValue>)],
    ) -> Result<(), SettingsError> {
        let _writer = self.writer.lock().unwrap();
        {
            let inner = self.inner.lock().unwrap();
            for (key, value) in values {
                let definition = inner
                    .extensions
                    .definition(key)
                    .ok_or_else(|| SettingsError::new(format!("未登録の拡張設定: {key}")))?;
                if !definition.allows_scope(&scope)
                    || value
                        .as_ref()
                        .is_some_and(|value| !definition.accepts(value))
                {
                    return Err(SettingsError::new(format!(
                        "拡張設定の値またはスコープが不正です: {key}"
                    )));
                }
            }
        }
        self.persist_updates(scope, values)
    }

    /// writer lock を保持したまま共通の文書保存経路を使う。
    fn persist_updates(
        &self,
        scope: SettingsScope,
        values: &[(&str, Option<SettingValue>)],
    ) -> Result<(), SettingsError> {
        // 保存中は state を触らない。遅い I/O の間も読み取りは待たせない。
        let (repository, document) = {
            let inner = self.inner.lock().unwrap();
            let owner = inner.owners.get(&scope).ok_or_else(|| {
                SettingsError::new(format!("設定の保存先がありません: {scope:?}"))
            })?;
            let mut document = owner.document.clone();
            let mut changed = false;
            for (key, value) in values {
                if document.values.get(*key) == value.as_ref() {
                    continue;
                }
                changed = true;
                match value {
                    Some(value) => {
                        document.values.insert((*key).to_owned(), value.clone());
                    }
                    None => {
                        document.values.remove(*key);
                    }
                }
            }
            if !changed {
                return Ok(());
            }
            (owner.repository.clone(), document)
        };
        repository.save(&document)?;
        {
            let mut inner = self.inner.lock().unwrap();
            if let Some(owner) = inner.owners.get_mut(&scope) {
                owner.document = document;
            }
        }
        self.publish();
        Ok(())
    }

    /// 変更の購読を開始する。購読中は最新の実効値だけを順に受け取る。
    pub fn subscribe(&self) -> SettingsWatch {
        let (sender, receiver) = mpsc::channel();
        self.inner.lock().unwrap().subscribers.push(sender);
        SettingsWatch(receiver)
    }

    fn publish(&self) {
        let resolved = self.resolved();
        let mut inner = self.inner.lock().unwrap();
        inner
            .subscribers
            .retain(|subscriber| subscriber.send(resolved.clone()).is_ok());
    }
}
