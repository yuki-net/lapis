use super::*;

#[gpui::test]
fn extension_locale_is_selectable_and_falls_back_when_disconnected(cx: &mut gpui::TestAppContext) {
    let (feature, session) = cx.update(|cx| {
            theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
            let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
            let session = settings.extension_contributions();
            let generation = session.begin_reload();
            session.apply(generation, serde_json::from_value(serde_json::json!({"extensions":[], "contributions":[{
                "extension_id":"dev.example.french", "declaration":{"schema":1,"translations":[{"target":"snowfairy.core","locale":"fr-FR","messages":{"settings.search.placeholder":"Rechercher"}}]}
            }]})).unwrap()).unwrap();
            SettingsCoordinator::init(settings, cx);
            let feature = cx.new(SettingsFeature::new);
            feature.update(cx, |feature, cx| feature.set_extension_contributions(Some(session.clone()), cx));
            (feature, session)
        });
    cx.update(|cx| {
        feature.update(cx, |feature, cx| {
            let definition = protocol_types::settings::catalog()
                .settings_of("language.locale")
                .find(|definition| definition.key == protocol_types::settings::UI_LOCALE)
                .unwrap();
            assert!(
                feature
                    .options(definition, cx)
                    .iter()
                    .any(|(value, _)| value.as_text() == Some("fr-FR"))
            );
            feature.choose(
                protocol_types::settings::UI_LOCALE,
                SettingValue::text("fr-FR"),
                cx,
            );
        });
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        assert_eq!(
            feature.read(cx).t("settings.search.placeholder"),
            "Rechercher"
        )
    });
    session.disconnect();
    cx.update(|cx| feature.update(cx, |feature, cx| feature.refresh_extension_locales(cx)));
    cx.update(|cx| {
        assert_eq!(
            feature.read(cx).t("settings.search.placeholder"),
            "Search settings"
        )
    });
}

#[gpui::test]
fn failed_management_keeps_current_and_next_state(cx: &mut gpui::TestAppContext) {
    let (feature, session) = cx.update(|cx| {
            theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
            let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
            let session = settings.extension_contributions();
            let generation = session.begin_reload();
            session.apply(generation, serde_json::from_value(serde_json::json!({"extensions":[{
                "id":"dev.example.terminal","version":"1.0.0","installed":true,"enabled":true,"active":true
            }], "contributions":[]})).unwrap()).unwrap();
            SettingsCoordinator::init(settings, cx);
            let feature = cx.new(SettingsFeature::new);
            feature.update(cx, |feature, cx| {
                feature.set_extension_contributions(Some(session.clone()), cx);
                feature.set_extension_manager(Some(Arc::new(|_, _, _| Err("forbidden".into()))));
                feature.set_workspace(None, Some("workspace-1".into()), cx);
                assert!(feature.visible_pages().contains(&"extensions.settings"));
                feature.set_extension_enabled("dev.example.terminal".into(), false, cx);
            });
            (feature, session)
        });
    let deadline = crate::time::Instant::now() + std::time::Duration::from_secs(3);
    while cx.update(|cx| feature.read(cx).extension_management_busy) {
        cx.run_until_parked();
        assert!(crate::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    cx.update(|cx| assert_eq!(feature.read(cx).message, "forbidden"));
    let snapshot = session.snapshot().unwrap();
    assert_eq!(snapshot.extensions()[0].active, Some(true));
    assert!(snapshot.extensions()[0].enabled);
    session.disconnect();
    cx.update(|cx| {
        assert!(
            !feature
                .read(cx)
                .visible_pages()
                .contains(&"extensions.settings")
        )
    });
}

#[cfg(not(target_family = "wasm"))]
#[gpui::test]
fn capability_failure_and_workspace_change_do_not_show_stale_approval(
    cx: &mut gpui::TestAppContext,
) {
    let (feature, session) = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        let session = settings.extension_contributions();
        let generation = session.begin_reload();
        session
            .apply(
                generation,
                serde_json::from_value(serde_json::json!({"extensions":[{
                "id":"dev.example.pty", "version":"1.0.0", "installed":true, "enabled":true
            }], "contributions":[]}))
                .unwrap(),
            )
            .unwrap();
        SettingsCoordinator::init(settings, cx);
        let feature = cx.new(SettingsFeature::new);
        feature.update(cx, |feature, cx| {
            feature.set_extension_contributions(Some(session.clone()), cx);
            feature.set_extension_capability_manager(Some(Arc::new(|_, id, action| {
                if action.is_some() {
                    return Err("forbidden".into());
                }
                Ok(client_state::HostExtensionCapabilitiesResponse {
                    id,
                    manifest_digest: "a".repeat(64),
                    capabilities: vec![client_state::HostExtensionCapability {
                        id: "process.pty".into(),
                        version: "1.0.0".into(),
                        approved: false,
                        supported: true,
                    }],
                })
            })));
            feature.set_workspace(None, Some("workspace-1".into()), cx);
            feature.manage_capabilities("dev.example.pty".into(), None, cx);
        });
        (feature, session)
    });
    let wait = |cx: &mut gpui::TestAppContext| {
        let deadline = crate::time::Instant::now() + std::time::Duration::from_secs(3);
        while cx.update(|cx| feature.read(cx).capability_busy) {
            cx.run_until_parked();
            assert!(crate::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    };
    wait(cx);
    feature.update(cx, |feature, cx| {
        assert!(!feature.capability_info.as_ref().unwrap().capabilities[0].approved);
        feature.manage_capabilities(
            "dev.example.pty".into(),
            Some(client_state::HostExtensionSetCapabilityRequest {
                id: "dev.example.pty".into(),
                manifest_digest: "a".repeat(64),
                capability: "process.pty".into(),
                version: "1.0.0".into(),
                approved: true,
            }),
            cx,
        );
    });
    wait(cx);
    feature.update(cx, |feature, cx| {
        assert_eq!(feature.message, "forbidden");
        assert!(!feature.capability_info.as_ref().unwrap().capabilities[0].approved);
        feature.set_workspace(None, Some("workspace-2".into()), cx);
        assert!(feature.capability_info.is_none());
    });
    session.disconnect();
}

#[gpui::test]
fn bundled_extensions_are_listed_with_a_badge_instead_of_the_toggle(cx: &mut gpui::TestAppContext) {
    let (feature, session) = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        let session = settings.extension_contributions();
        let generation = session.begin_reload();
        session.apply(generation, serde_json::from_value(serde_json::json!({"extensions":[
            {"id":"snowfairy.terminal","version":"0.2.0","installed":true,"enabled":true,"active":true,"bundled":true},
            {"id":"dev.example.plain","version":"1.0.0","installed":true,"enabled":true}
        ], "contributions":[]})).unwrap()).unwrap();
        SettingsCoordinator::init(settings, cx);
        let feature = cx.new(SettingsFeature::new);
        feature.update(cx, |feature, cx| feature.set_extension_contributions(Some(session.clone()), cx));
        (feature, session)
    });
    cx.update(|cx| {
        feature.update(cx, |feature, cx| {
            let snapshot = feature
                .extension
                .as_ref()
                .and_then(|session| session.snapshot())
                .unwrap();
            let bundled = snapshot
                .extensions()
                .iter()
                .find(|entry| entry.id == "snowfairy.terminal")
                .unwrap();
            assert!(bundled.bundled);
            assert!(SettingsFeature::bundled_badge_shown(bundled));
            let plain = snapshot
                .extensions()
                .iter()
                .find(|entry| entry.id == "dev.example.plain")
                .unwrap();
            // bundled を書かない旧 Host の宣言は false として読む。
            assert!(!plain.bundled);
            assert!(!SettingsFeature::bundled_badge_shown(plain));
            // バッジの文言はロケールから解決でき、一覧の描画もバッジ分岐を通る。
            assert_eq!(feature.t("settings.extensions.bundled"), "Bundled");
            let _page = feature.render_extensions_page(cx);
        });
    });
    session.disconnect();
}
