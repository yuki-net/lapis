use super::*;
use protocol_types::settings::{HostId, ProjectId};
use protocol_types::settings::{TERMINAL_FONT_SIZE, UI_THEME};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct MemoryRepository {
    document: Mutex<SettingsDocument>,
    fail: AtomicBool,
    saves: AtomicUsize,
    on_save: Option<Box<dyn Fn() + Send + Sync>>,
}

impl MemoryRepository {
    fn new(scope: SettingsScope) -> Self {
        Self {
            document: Mutex::new(SettingsDocument::empty(scope)),
            fail: AtomicBool::new(false),
            saves: AtomicUsize::new(0),
            on_save: None,
        }
    }

    fn failing(scope: SettingsScope) -> Self {
        let repository = Self::new(scope);
        repository.fail.store(true, Ordering::SeqCst);
        repository
    }
}

impl SettingsRepository for MemoryRepository {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        Ok(self.document.lock().unwrap().clone())
    }

    fn save(&self, document: &SettingsDocument) -> Result<(), SettingsError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(SettingsError::new("settings storage unavailable"));
        }
        if let Some(callback) = &self.on_save {
            callback();
        }
        self.saves.fetch_add(1, Ordering::SeqCst);
        *self.document.lock().unwrap() = document.clone();
        Ok(())
    }
}

fn model(context: SettingsContext) -> (SettingsModel, Arc<MemoryRepository>) {
    let model = SettingsModel::new(context);
    let repository = Arc::new(MemoryRepository::new(SettingsScope::User));
    model
        .attach(SettingsScope::User, repository.clone())
        .unwrap();
    (model, repository)
}

fn extension_definition() -> ExtensionSettingDefinition {
    ExtensionSettingDefinition {
        name: "font-size".into(),
        value_kind: protocol_types::settings::ValueKind::Integer,
        scopes: vec![protocol_types::settings::ScopeKind::User],
        default: Some(SettingValue::integer(12)),
        allowed_values: None,
    }
}

#[test]
fn extension_settings_are_validated_saved_and_restored_after_disable() {
    let (model, repository) = model(SettingsContext::new());
    let key = "extensions/dev.example.terminal/font-size";
    model
        .register_extension_settings("dev.example.terminal", vec![extension_definition()])
        .unwrap();
    let watch = model.subscribe();
    assert_eq!(
        model.resolved().extension_setting(key).unwrap().value(),
        Some(&SettingValue::integer(12))
    );
    assert!(
        model
            .update_extension(
                SettingsScope::User,
                &[(key, Some(SettingValue::text("bad")))]
            )
            .is_err()
    );
    assert!(
        model
            .update_extension(
                SettingsScope::User,
                &[("extensions/other/value", Some(SettingValue::integer(14)))]
            )
            .is_err()
    );
    assert!(watch.try_recv().is_err());
    model
        .update_extension(
            SettingsScope::User,
            &[(key, Some(SettingValue::integer(16)))],
        )
        .unwrap();
    assert_eq!(
        watch
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .extension_setting(key)
            .unwrap()
            .value(),
        Some(&SettingValue::integer(16))
    );
    assert_eq!(
        repository.document.lock().unwrap().values.get(key),
        Some(&SettingValue::integer(16))
    );
    assert!(model.unregister_extension_settings("dev.example.terminal"));
    assert!(model.resolved().extension_setting(key).is_none());
    // 無効中の他の設定変更でも拡張の値を消さない。
    model
        .set(
            SettingsScope::User,
            UI_THEME,
            SettingValue::text("snowfairy.white"),
        )
        .unwrap();
    assert_eq!(
        repository.document.lock().unwrap().values.get(key),
        Some(&SettingValue::integer(16))
    );
    let restarted = SettingsModel::new(SettingsContext::new());
    restarted
        .attach(SettingsScope::User, repository.clone())
        .unwrap();
    assert!(restarted.resolved().extension_setting(key).is_none());
    restarted
        .register_extension_settings("dev.example.terminal", vec![extension_definition()])
        .unwrap();
    assert_eq!(
        restarted.resolved().extension_setting(key).unwrap().value(),
        Some(&SettingValue::integer(16))
    );
    assert_eq!(restarted.resolved().theme(), "snowfairy.white");
}

#[test]
fn extension_registration_is_atomic_for_invalid_stored_values() {
    let (model, repository) = model(SettingsContext::new());
    let key = "extensions/dev.example.terminal/font-size";
    // 無効な拡張の保存値は壊さず読み、再有効化時に定義と照合する。
    repository
        .document
        .lock()
        .unwrap()
        .values
        .insert(key.into(), SettingValue::text("wrong"));
    model
        .attach(SettingsScope::User, repository.clone())
        .unwrap();
    assert!(
        model
            .register_extension_settings("dev.example.terminal", vec![extension_definition()])
            .is_err()
    );
    assert!(model.resolved().extension_setting(key).is_none());
    assert_eq!(
        repository.document.lock().unwrap().values.get(key),
        Some(&SettingValue::text("wrong"))
    );
    assert_eq!(repository.saves.load(Ordering::SeqCst), 0);
}

#[test]
fn attaching_keeps_rejecting_unknown_non_extension_keys() {
    let repository = Arc::new(MemoryRepository::new(SettingsScope::User));
    repository
        .document
        .lock()
        .unwrap()
        .values
        .insert("unknown.key".into(), SettingValue::text("x"));
    let model = SettingsModel::new(SettingsContext::new());
    assert!(model.attach(SettingsScope::User, repository).is_err());
}

#[test]
fn extension_save_failure_does_not_publish_or_change_state() {
    let model = SettingsModel::new(SettingsContext::new());
    model
        .attach(
            SettingsScope::User,
            Arc::new(MemoryRepository::failing(SettingsScope::User)),
        )
        .unwrap();
    model
        .register_extension_settings("dev.example.terminal", vec![extension_definition()])
        .unwrap();
    let watch = model.subscribe();
    let key = "extensions/dev.example.terminal/font-size";
    assert!(
        model
            .update_extension(
                SettingsScope::User,
                &[(key, Some(SettingValue::integer(18)))]
            )
            .is_err()
    );
    assert!(watch.try_recv().is_err());
    assert_eq!(
        model.resolved().extension_setting(key).unwrap().value(),
        Some(&SettingValue::integer(12))
    );
}

#[test]
fn extension_scopes_override_without_leaking_other_projects() {
    let context = SettingsContext::new().with_project(ProjectId::new("snowfairy"));
    let model = SettingsModel::new(context);
    let key = "extensions/dev.example.terminal/font-size";
    let mut definition = extension_definition();
    definition
        .scopes
        .push(protocol_types::settings::ScopeKind::ProjectLocal);
    model
        .register_extension_settings("dev.example.terminal", vec![definition])
        .unwrap();
    let user = Arc::new(MemoryRepository::new(SettingsScope::User));
    let local_scope = SettingsScope::ProjectLocal {
        id: ProjectId::new("snowfairy"),
    };
    let local = Arc::new(MemoryRepository::new(local_scope.clone()));
    model.attach(SettingsScope::User, user).unwrap();
    model.attach(local_scope.clone(), local).unwrap();
    model
        .update_extension(
            SettingsScope::User,
            &[(key, Some(SettingValue::integer(13)))],
        )
        .unwrap();
    model
        .update_extension(
            local_scope.clone(),
            &[(key, Some(SettingValue::integer(17)))],
        )
        .unwrap();
    let resolved = model.resolved();
    let setting = resolved.extension_setting(key).unwrap();
    assert_eq!(setting.value(), Some(&SettingValue::integer(17)));
    assert_eq!(setting.origin(), Some(&local_scope));
    let forbidden = SettingsScope::Host {
        id: HostId::new("host"),
    };
    assert!(
        model
            .update_extension(forbidden, &[(key, Some(SettingValue::integer(22)))])
            .is_err()
    );
    model.update_extension(local_scope, &[(key, None)]).unwrap();
    assert_eq!(
        model.resolved().extension_setting(key).unwrap().value(),
        Some(&SettingValue::integer(13))
    );
}

#[test]
fn set_persists_and_notifies_subscribers() {
    let (model, repository) = model(SettingsContext::new());
    let watch = model.subscribe();
    model
        .set(
            SettingsScope::User,
            UI_THEME,
            SettingValue::text("snowfairy.white"),
        )
        .unwrap();
    let resolved = watch.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(resolved.theme(), "snowfairy.white");
    assert_eq!(repository.saves.load(Ordering::SeqCst), 1);
    assert_eq!(
        repository.document.lock().unwrap().get(UI_THEME),
        Some(&SettingValue::text("snowfairy.white"))
    );
}

#[test]
fn failed_save_keeps_the_previous_value() {
    let context = SettingsContext::new();
    let model = SettingsModel::new(context);
    model
        .attach(
            SettingsScope::User,
            Arc::new(MemoryRepository::failing(SettingsScope::User)),
        )
        .unwrap();
    let watch = model.subscribe();
    assert!(
        model
            .set(
                SettingsScope::User,
                UI_THEME,
                SettingValue::text("snowfairy.white")
            )
            .is_err()
    );
    assert!(watch.try_recv().is_err());
    assert_eq!(model.resolved().theme(), "snowfairy.dark");
}

#[test]
fn saving_an_unchanged_value_skips_persistence() {
    let (model, repository) = model(SettingsContext::new());
    model
        .set(
            SettingsScope::User,
            TERMINAL_FONT_SIZE,
            SettingValue::integer(14),
        )
        .unwrap();
    model
        .set(
            SettingsScope::User,
            TERMINAL_FONT_SIZE,
            SettingValue::integer(14),
        )
        .unwrap();
    assert_eq!(repository.saves.load(Ordering::SeqCst), 1);
}

#[test]
fn definitions_restrict_which_scopes_can_store_a_key() {
    let model =
        SettingsModel::new(SettingsContext::new().with_project(ProjectId::new("snowfairy")));
    model
        .attach(
            SettingsScope::User,
            Arc::new(MemoryRepository::new(SettingsScope::User)),
        )
        .unwrap();
    model
        .attach(
            SettingsScope::ProjectLocal {
                id: ProjectId::new("snowfairy"),
            },
            Arc::new(MemoryRepository::new(SettingsScope::ProjectLocal {
                id: ProjectId::new("snowfairy"),
            })),
        )
        .unwrap();
    assert!(
        model
            .set(
                SettingsScope::ProjectLocal {
                    id: ProjectId::new("snowfairy")
                },
                UI_THEME,
                SettingValue::text("snowfairy.white"),
            )
            .is_err()
    );
    assert!(
        model
            .set(
                SettingsScope::ProjectLocal {
                    id: ProjectId::new("snowfairy")
                },
                TERMINAL_FONT_SIZE,
                SettingValue::integer(16),
            )
            .is_ok()
    );
    assert_eq!(model.resolved().terminal_font_size(), Some(16));
}

#[test]
fn attaching_rejects_a_document_for_another_scope() {
    let model = SettingsModel::new(SettingsContext::new().with_host(HostId::new("host-a")));
    let repository = Arc::new(MemoryRepository::new(SettingsScope::Host {
        id: HostId::new("host-b"),
    }));
    assert!(
        model
            .attach(
                SettingsScope::Host {
                    id: HostId::new("host-a")
                },
                repository
            )
            .is_err()
    );
}

#[test]
fn reads_do_not_wait_for_a_slow_save() {
    struct SlowRepository {
        document: Mutex<SettingsDocument>,
        started: mpsc::Sender<()>,
        release: Mutex<Receiver<()>>,
    }

    impl SettingsRepository for SlowRepository {
        fn load(&self) -> Result<SettingsDocument, SettingsError> {
            Ok(self.document.lock().unwrap().clone())
        }

        fn save(&self, document: &SettingsDocument) -> Result<(), SettingsError> {
            self.started.send(()).unwrap();
            self.release.lock().unwrap().recv().unwrap();
            *self.document.lock().unwrap() = document.clone();
            Ok(())
        }
    }

    let (started, started_rx) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let model = Arc::new(SettingsModel::new(SettingsContext::new()));
    model
        .attach(
            SettingsScope::User,
            Arc::new(SlowRepository {
                document: Mutex::new(SettingsDocument::empty(SettingsScope::User)),
                started,
                release: Mutex::new(release_rx),
            }),
        )
        .unwrap();

    let writer_model = model.clone();
    let writer = std::thread::spawn(move || {
        writer_model.set(
            SettingsScope::User,
            UI_THEME,
            SettingValue::text("snowfairy.white"),
        )
    });
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(model.resolved().theme(), "snowfairy.dark");
    release.send(()).unwrap();
    writer.join().unwrap().unwrap();
    assert_eq!(model.resolved().theme(), "snowfairy.white");
}
