use super::*;

#[gpui::test]
fn changes_from_different_windows_keep_the_other_theme_selection(cx: &mut gpui::TestAppContext) {
    let (first, second) = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        (cx.new(SettingsFeature::new), cx.new(SettingsFeature::new))
    });
    cx.run_until_parked();
    cx.update(|cx| {
        first.update(cx, |feature, cx| {
            feature.choose(
                protocol_types::settings::UI_THEME,
                SettingValue::text("snowfairy.white"),
                cx,
            )
        });
        second.update(cx, |feature, cx| {
            feature.choose(
                protocol_types::settings::UI_SYNTAX_THEME,
                SettingValue::text(SyntaxTheme::Zed.as_id()),
                cx,
            )
        });
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        assert_eq!(theme::active_id(cx).as_str(), "snowfairy.white");
        assert_eq!(theme::syntax::active_family(cx), SyntaxTheme::Zed);
    });
}

#[gpui::test]
fn two_features_observe_shared_theme_syntax_and_locale(cx: &mut gpui::TestAppContext) {
    let (first, second) = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        (cx.new(SettingsFeature::new), cx.new(SettingsFeature::new))
    });
    cx.run_until_parked();
    cx.update(|cx| {
        first.update(cx, |feature, cx| {
            feature.choose(
                protocol_types::settings::UI_THEME,
                SettingValue::text("snowfairy.white"),
                cx,
            )
        });
        second.update(cx, |feature, cx| {
            feature.choose(
                protocol_types::settings::UI_SYNTAX_THEME,
                SettingValue::text(SyntaxTheme::Zed.as_id()),
                cx,
            )
        });
        first.update(cx, |feature, cx| {
            feature.choose(
                protocol_types::settings::UI_LOCALE,
                SettingValue::text("ja-JP"),
                cx,
            )
        });
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        for feature in [&first, &second] {
            let values = &feature.read(cx).values;
            assert_eq!(values.theme(), "snowfairy.white");
            assert_eq!(values.syntax_theme(), Some(SyntaxTheme::Zed));
            assert_eq!(values.locale().as_str(), "ja-JP");
        }
    });
}

#[gpui::test]
fn settings_navigation_renders_only_leaf_pages(cx: &mut gpui::TestAppContext) {
    let catalog = catalog_for_tests();
    let leaf = catalog
        .categories()
        .iter()
        .flat_map(|category| category.groups.iter())
        .flat_map(|group| group.pages.iter())
        .count()
        + catalog.appended_pages().count();
    assert_eq!(leaf, catalog.pages().len());
    assert!(catalog.first_page().is_some());
    let _ = cx;
}

/// Host が公開した profile が Settings の候補になることを、描画と同じ経路で確かめる。
#[gpui::test]
fn default_terminal_profile_options_come_from_the_published_catalog(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        crate::features::settings_sources::SettingsSources::init(cx);
        // Terminal は Host の profile 一覧を設定の供給元として公開する。
        let catalog = crate::features::terminal::register_settings_source(cx);
        crate::features::terminal::publish_test_profile_catalog(
            &protocol_types::terminal::TerminalProfiles::new(
                vec![
                    protocol_types::terminal::TerminalProfile::new(
                        "powershell",
                        "PowerShell",
                        "powershell.exe",
                    ),
                    protocol_types::terminal::TerminalProfile::new(
                        "cmd",
                        "Command Prompt",
                        "cmd.exe",
                    ),
                ],
                Some(protocol_types::terminal::TerminalProfileId::new(
                    "powershell",
                )),
            ),
            &catalog,
            cx,
        );
    });
    let feature = cx.update(|cx| cx.new(SettingsFeature::new));
    let definition = protocol_types::settings::catalog()
        .definition(protocol_types::settings::TERMINAL_DEFAULT_PROFILE)
        .expect("定義がある");
    feature.update(cx, |feature, cx| {
        let options = feature.options(definition, cx);
        let values = options
            .iter()
            .map(|(value, label)| {
                (
                    value.as_text().unwrap_or_default().to_owned(),
                    label.clone(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            vec![
                ("powershell".to_owned(), "PowerShell".to_owned()),
                ("cmd".to_owned(), "Command Prompt".to_owned()),
            ]
        );
        // 未保存の既定値は Host の既定 profile を選択状態にする。
        assert_eq!(
            feature
                .effective_value(definition, cx)
                .and_then(|value| value.as_text().map(ToOwned::to_owned)),
            Some("powershell".to_owned())
        );
    });
}
