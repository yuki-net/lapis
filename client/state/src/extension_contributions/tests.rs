use super::*;
use crate::SettingsSession;
use protocol_types::settings::{SettingsDocument, SettingsRepository};
use serde_json::json;

struct Memory(Mutex<SettingsDocument>);
impl SettingsRepository for Memory {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn save(&self, document: &SettingsDocument) -> Result<(), SettingsError> {
        *self.0.lock().unwrap() = document.clone();
        Ok(())
    }
}

fn response(default: i64) -> HostExtensionsListResponse {
    serde_json::from_value(json!({"extensions":[], "contributions":[{
            "extension_id":"dev.example.terminal",
            "declaration":{"schema":1,"default_locale":"en-US",
                "settings":[{"definition":{"name":"size","value_kind":"integer","scopes":["user"],"default":default,"allowed_values":null},"label":"terminal.size"}],
                "translations":[{"target":"dev.example.terminal","locale":"en-US","messages":{"terminal.size":"Size"}}]}
        },{
            "extension_id":"dev.example.japanese",
            "declaration":{"schema":1,"translations":[{"target":"dev.example.terminal","locale":"ja-JP","messages":{"terminal.size":"サイズ"}}]}
        }]})).unwrap()
}

#[test]
fn view_availability_uses_running_state_and_matching_declaration() {
    let mut response: HostExtensionsListResponse = serde_json::from_value(json!({
            "extensions":[{"id":"dev.example.terminal", "version":"1.0.0", "installed":true, "enabled":false, "active":true}],
            "contributions":[{"extension_id":"dev.example.terminal",
                "declaration":{"schema":1,"translations":[{"target":"dev.example.terminal","locale":"en-US","messages":{"terminal.title":"Terminal"}},{"target":"dev.example.terminal","locale":"ja-JP","messages":{"terminal.title":"ターミナル"}}]},
                "views":{"schema":1,"views":[{"id":"dev.example.terminal.view", "content_type":"example.grid.v1", "title":"terminal.title", "default_zone":"bottom"}]}}]
        })).unwrap();
    let check = |response: &HostExtensionsListResponse| {
        build_snapshot(response.extensions.clone(), response.contributions.clone())
            .unwrap()
            .has_active_view("dev.example.terminal", "example.grid.v1")
    };
    assert!(check(&response)); // enabled は次回起動の設定。
    let snapshot =
        build_snapshot(response.extensions.clone(), response.contributions.clone()).unwrap();
    let view = snapshot
        .active_view("dev.example.terminal", "example.grid.v1")
        .unwrap();
    assert_eq!(view.id, "dev.example.terminal.view");
    assert_eq!(
        view.default_zone,
        protocol_types::extension_ui::ContributedZone::Bottom
    );
    assert_eq!(
        snapshot.resolve_text(
            "dev.example.terminal",
            &LocaleId::new("fr-FR"),
            &MessageId::new(view.title.clone())
        ),
        "Terminal"
    );
    assert_eq!(
        snapshot.resolve_text(
            "dev.example.terminal",
            &LocaleId::new("ja-JP"),
            &MessageId::new(view.title.clone())
        ),
        "ターミナル"
    );
    response.extensions[0].active = Some(false);
    assert!(!check(&response));
    response.extensions[0].active = None;
    assert!(!check(&response));
    response.extensions[0].active = Some(true);
    response.contributions[0].views.as_mut().unwrap().views[0].content_type = "other.grid".into();
    assert!(!check(&response));
}

#[test]
fn active_views_include_all_running_owners_and_keep_declared_identity() {
    let response: HostExtensionsListResponse = serde_json::from_value(json!({
            "extensions": [
                {"id":"example.one", "version":"1.0.0", "installed":true, "enabled":false, "active":true},
                {"id":"example.two", "version":"1.0.0", "installed":true, "enabled":true, "active":true},
                {"id":"example.disabled", "version":"1.0.0", "installed":true, "enabled":true, "active":false}
            ],
            "contributions": [
                {"extension_id":"example.one", "declaration":{"schema":1,"translations":[{"target":"example.one","locale":"en-US","messages":{"title":"One"}}]},
                 "views":{"schema":1,"views":[{"id":"example.one.view","content_type":"example.grid.v1","title":"title","default_zone":"left"}]}},
                {"extension_id":"example.two", "declaration":{"schema":1,"translations":[{"target":"example.two","locale":"en-US","messages":{"title":"Two"}}]},
                 "views":{"schema":1,"views":[{"id":"example.two.view","content_type":"example.grid.v1","title":"title","default_zone":"bottom"}]}},
                {"extension_id":"example.disabled", "declaration":{"schema":1,"translations":[{"target":"example.disabled","locale":"en-US","messages":{"title":"Disabled"}}]},
                 "views":{"schema":1,"views":[{"id":"example.disabled.view","content_type":"example.grid.v1","title":"title","default_zone":"right"}]}}
            ]
        })).unwrap();
    let snapshot = build_snapshot(response.extensions, response.contributions).unwrap();
    let views: Vec<_> = snapshot
        .active_views()
        .map(|(owner, view)| (owner, view.id.as_str()))
        .collect();
    assert_eq!(
        views,
        [
            ("example.one", "example.one.view"),
            ("example.two", "example.two.view")
        ]
    );
}

fn session() -> (SettingsSession, Arc<Memory>) {
    let repository = Arc::new(Memory(Mutex::new(SettingsDocument::empty(
        SettingsScope::User,
    ))));
    (
        SettingsSession::load(repository.clone()).unwrap(),
        repository,
    )
}

#[test]
fn core_translation_reaches_localizer_and_falls_back_after_disconnect() {
    let (settings, _) = session();
    let session = settings.extension_contributions();
    let generation = session.begin_reload();
    let response = serde_json::from_value(json!({"extensions":[], "contributions":[{
            "extension_id":"dev.example.french",
            "declaration":{"schema":1,"translations":[{"target":"snowfairy.core","locale":"fr-FR","messages":{"command.save-document":"Enregistrer"}}]}
        }]})).unwrap();
    assert!(session.apply(generation, response).unwrap());
    // 本体の同梱データは client-ui-kit が持つ。ここでは接続が渡した
    // 外部言語パックだけを検証し、解決と既定言語へのfallbackは本体側の
    // Localizer テストが担う。
    let snapshot = session.snapshot().unwrap();
    let french = snapshot
        .core_locales()
        .iter()
        .find(|pack| pack.manifest.id == LocaleId::new("fr-FR"))
        .expect("french locale pack");
    assert_eq!(
        french.resolve(&MessageId::new("command.save-document")),
        Some("Enregistrer")
    );
    session.disconnect();
    assert!(session.snapshot().is_none());
}

#[test]
fn accepts_only_latest_reply_and_clears_only_its_own_connection() {
    let (settings, _) = session();
    let first = settings.extension_contributions();
    let second = settings.extension_contributions();
    let events = first.subscribe();
    let stale = first.begin_reload();
    let current = first.begin_reload();
    let second_generation = second.begin_reload();
    assert!(first.apply(current, response(12)).unwrap());
    assert!(events.try_recv().unwrap().is_some());
    assert!(second.apply(second_generation, response(12)).unwrap());
    assert!(!first.apply(stale, response(99)).unwrap());
    let snapshot = first.snapshot().unwrap();
    assert_eq!(
        snapshot.resolve_text(
            "dev.example.terminal",
            &LocaleId::new("ja-JP"),
            &MessageId::new("terminal.size")
        ),
        "サイズ"
    );
    assert_eq!(
        snapshot.resolve_text(
            "dev.example.terminal",
            &LocaleId::new("fr-FR"),
            &MessageId::new("terminal.size")
        ),
        "Size"
    );
    first.disconnect();
    assert!(events.try_recv().unwrap().is_none());
    assert!(first.snapshot().is_none());
    assert!(second.snapshot().is_some());
    assert!(!first.apply(current, response(12)).unwrap());
}

#[test]
fn chrome_declarations_follow_running_extensions_and_reject_collisions() {
    let mut response: HostExtensionsListResponse = serde_json::from_value(json!({
            "extensions":[
                {"id":"dev.example.one","version":"1.0.0","installed":true,"enabled":true,"active":true}
            ],
            "contributions":[{
                "extension_id":"dev.example.one",
                "declaration":{"schema":1,"translations":[
                    {"target":"dev.example.one","locale":"en-US","messages":{"save":"Save"}}
                ]},
                "chrome":{"schema":1,
                    "commands":[{"id":"dev.example.one.save","label":"save","icon":"save"}],
                    "items":[{"id":"dev.example.one.save","command":"dev.example.one.save","surface":"top-bar","region":"end","order":0}],
                    "menu_items":[{"id":"dev.example.one.save","menu":"file","label":"save","command":"dev.example.one.save","order":0}]
                }
            }]
        })).unwrap();
    let snapshot =
        build_snapshot(response.extensions.clone(), response.contributions.clone()).unwrap();
    assert_eq!(snapshot.active_chrome().count(), 1);
    response.extensions[0].active = Some(false);
    let snapshot =
        build_snapshot(response.extensions.clone(), response.contributions.clone()).unwrap();
    assert_eq!(snapshot.active_chrome().count(), 0);

    let mut duplicate = response.contributions[0].clone();
    duplicate.extension_id = "dev.example.two".into();
    duplicate.chrome.as_mut().unwrap().commands[0].id = "dev.example.one.save".into();
    duplicate.chrome.as_mut().unwrap().items.clear();
    duplicate.chrome.as_mut().unwrap().menu_items.clear();
    response.contributions.push(duplicate);
    assert!(build_snapshot(response.extensions, response.contributions).is_err());
}

#[test]
fn invalid_or_conflicting_declarations_never_replace_the_snapshot() {
    let (settings, _) = session();
    let first = settings.extension_contributions();
    let second = settings.extension_contributions();
    let first_generation = first.begin_reload();
    first.apply(first_generation, response(12)).unwrap();
    let second_generation = second.begin_reload();
    assert!(second.apply(second_generation, response(20)).is_err());
    assert!(second.snapshot().is_none());
    assert_eq!(
        first
            .resolved()
            .unwrap()
            .extension_setting("extensions/dev.example.terminal/size")
            .unwrap()
            .value(),
        Some(&SettingValue::integer(12))
    );
    let mut duplicate = response(12);
    duplicate
        .contributions
        .push(duplicate.contributions[0].clone());
    let generation = first.begin_reload();
    assert!(first.apply(generation, duplicate).is_err());
    assert_eq!(first.snapshot().unwrap().contributions().len(), 2);
    let mut invalid_id = response(12);
    invalid_id.contributions[0].extension_id = "CON".to_owned();
    assert!(first.apply(generation, invalid_id).is_err());
    assert_eq!(first.snapshot().unwrap().contributions().len(), 2);
    let mut invalid_view = response(12);
    invalid_view.contributions[0].views = Some(
        serde_json::from_value(json!({
            "schema": 1,
            "views": [{
                "id": "another.extension.view",
                "content_type": "snowfairy.content.terminal-grid.v1",
                "title": "terminal.size",
                "default_zone": "bottom",
                "multiple_instances": true,
                "open_command": "dev.example.terminal.open"
            }]
        }))
        .unwrap(),
    );
    assert!(first.apply(generation, invalid_view).is_err());
    assert_eq!(first.snapshot().unwrap().contributions().len(), 2);
    first.disconnect();
    assert!(second.apply(second_generation, response(20)).unwrap());
}

#[test]
fn scope_validation_and_persistent_values_survive_disconnect() {
    let (settings, repository) = session();
    let source = settings.extension_contributions();
    let generation = source.begin_reload();
    source.apply(generation, response(12)).unwrap();
    let key = "extensions/dev.example.terminal/size";
    assert!(
        source
            .update(
                SettingsScope::User,
                &[(key, Some(SettingValue::text("bad")))]
            )
            .is_err()
    );
    source
        .update(
            SettingsScope::User,
            &[(key, Some(SettingValue::integer(18)))],
        )
        .unwrap();
    assert_eq!(
        repository.0.lock().unwrap().values.get(key),
        Some(&SettingValue::integer(18))
    );
    source.disconnect();
    assert!(
        source
            .update(
                SettingsScope::User,
                &[(key, Some(SettingValue::integer(19)))]
            )
            .is_err()
    );
    let generation = source.begin_reload();
    source.apply(generation, response(12)).unwrap();
    assert_eq!(
        source
            .resolved()
            .unwrap()
            .extension_setting(key)
            .unwrap()
            .value(),
        Some(&SettingValue::integer(18))
    );
    assert!(
        source
            .update(
                SettingsScope::Host {
                    id: protocol_types::settings::HostId::new("other")
                },
                &[(key, Some(SettingValue::integer(19)))]
            )
            .is_err()
    );
}
