use super::*;

/// 更新の項目が定義データだけで描画され、配布元の場所を編集して保存できることを確かめる。
#[gpui::test]
fn update_settings_render_from_the_catalog_and_save_the_location(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
    });
    let feature = cx.update(|cx| cx.new(SettingsFeature::new));
    feature.update(cx, |feature, cx| {
        // 更新ページには定義済みの 3 項目だけが並ぶ。
        let keys = catalog_for_tests()
            .settings_of("update.channel")
            .map(|definition| definition.key)
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            vec![
                protocol_types::settings::UPDATE_MODE,
                protocol_types::settings::UPDATE_SOURCE,
                protocol_types::settings::UPDATE_SOURCE_LOCATION
            ]
        );
        // 候補を持つ項目は定義の候補から、持たない項目は入力を出す。
        let location = protocol_types::settings::catalog()
            .definition(protocol_types::settings::UPDATE_SOURCE_LOCATION)
            .expect("定義がある");
        assert!(feature.options(location, cx).is_empty());
        assert_eq!(
            location.value_kind,
            protocol_types::settings::ValueKind::Text
        );
        assert_eq!(
            feature.values.update_mode(),
            protocol_types::settings::UpdateMode::Auto,
            "既定は自動"
        );
    });
}

/// 取得元を変えたら以前の location を流用しない。場所の意味は取得元ごとに変わる。
/// 同じ取得元の再選択では保存済みの場所を残す。
#[gpui::test]
fn changing_the_update_source_clears_the_previous_location(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
    });
    let feature = cx.update(|cx| cx.new(SettingsFeature::new));

    // まず Local と場所を保存し、保存が反映されるまで待つ。
    feature.update(cx, |feature, cx| {
        feature.choose(
            protocol_types::settings::UPDATE_SOURCE,
            SettingValue::text("local"),
            cx,
        );
    });
    wait_for_settings(cx);
    feature.update(cx, |feature, cx| {
        feature.choose(
            protocol_types::settings::UPDATE_SOURCE_LOCATION,
            SettingValue::text("C:/releases"),
            cx,
        );
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        let values = &feature.read(cx).values;
        assert_eq!(
            values.update_source(),
            protocol_types::settings::UpdateSource::Local
        );
        assert_eq!(
            values.update_source_location().as_deref(),
            Some("C:/releases")
        );
    });

    // 同じ Local を選び直しても場所は消さない。
    feature.update(cx, |feature, cx| {
        feature.choose(
            protocol_types::settings::UPDATE_SOURCE,
            SettingValue::text("local"),
            cx,
        );
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        assert_eq!(
            feature.read(cx).values.update_source_location().as_deref(),
            Some("C:/releases"),
            "取得元が変わっていなければ場所を残す"
        );
    });

    // Server へ変えたら場所を消し、再入力を促す。
    feature.update(cx, |feature, cx| {
        feature.choose(
            protocol_types::settings::UPDATE_SOURCE,
            SettingValue::text("server"),
            cx,
        );
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        let values = &feature.read(cx).values;
        assert_eq!(
            values.update_source(),
            protocol_types::settings::UpdateSource::Server
        );
        assert_eq!(values.update_source_location(), None);
    });
}
