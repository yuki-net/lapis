use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::settings_resolve::ResolvedSettings;
use protocol_types::settings::{
    DefinitionCatalog, ExtensionSettingDefinition, ExtensionSettingsCatalog, SettingKey,
    SettingValue, SettingsContext, SettingsDocument, SettingsError, SettingsRepository,
    SettingsScope, catalog,
};

struct Owner {
    repository: Arc<dyn SettingsRepository>,
    document: SettingsDocument,
}

struct Inner {
    context: SettingsContext,
    extensions: ExtensionSettingsCatalog,
    contribution_catalogs: BTreeMap<u64, ExtensionSettingsCatalog>,
    next_contribution_source: u64,
    owners: BTreeMap<SettingsScope, Owner>,
    subscribers: Vec<mpsc::Sender<ResolvedSettings>>,
}

/// 設定値の共有 state。書き込みは所有者の repository を通し、成功後だけ購読者へ通知する。
pub struct SettingsModel {
    catalog: &'static DefinitionCatalog,
    /// 書き込みを直列化し、保存順と通知順を一致させる。
    writer: Mutex<()>,
    inner: Mutex<Inner>,
}

impl SettingsModel {
    pub fn new(context: SettingsContext) -> Self {
        Self::with_catalog(catalog(), context)
    }

    pub fn with_catalog(catalog: &'static DefinitionCatalog, context: SettingsContext) -> Self {
        Self {
            catalog,
            writer: Mutex::new(()),
            inner: Mutex::new(Inner {
                context,
                extensions: ExtensionSettingsCatalog::default(),
                contribution_catalogs: BTreeMap::new(),
                next_contribution_source: 1,
                owners: BTreeMap::new(),
                subscribers: Vec::new(),
            }),
        }
    }

    pub fn catalog(&self) -> &'static DefinitionCatalog {
        self.catalog
    }

    pub fn context(&self) -> SettingsContext {
        self.inner.lock().unwrap().context.clone()
    }
}

mod model;
#[cfg(test)]
mod tests;
mod watch;

pub use watch::SettingsWatch;
