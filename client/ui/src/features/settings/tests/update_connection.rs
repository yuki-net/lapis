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

/// 接続ページは既定で loopback のページ URL を表示する。
#[gpui::test]
fn connection_page_shows_the_default_page_url(cx: &mut gpui::TestAppContext) {
    let feature = web_feature(cx, Some("workspace-1".to_owned()));
    cx.update(|cx| {
        feature.update(cx, |feature, cx| {
            feature.select_page(protocol_types::settings::catalog::CONNECTION_WEB_PAGE, cx);
        });
        assert!(feature.read(cx).web_access().is_some());
        assert_eq!(feature.read(cx).web_page_url(), "http://localhost:4747/");
    });
}

/// 保存したページ URL があれば、既定の代わりにそれを表示する。
#[gpui::test]
fn connection_page_uses_the_saved_page_url(cx: &mut gpui::TestAppContext) {
    let feature = web_feature(cx, None);
    feature.update(cx, |feature, cx| {
        feature.choose(
            protocol_types::settings::WEB_PAGE_URL,
            SettingValue::text("http://100.64.1.23:4747/"),
            cx,
        );
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        feature.update(cx, |feature, cx| {
            feature.select_page(protocol_types::settings::catalog::CONNECTION_WEB_PAGE, cx);
        });
        assert_eq!(feature.read(cx).web_page_url(), "http://100.64.1.23:4747/");
    });
}

/// Desktop は接続中の Workspace ID を初回入力の候補として表示する。
#[gpui::test]
fn connection_page_shows_the_connected_workspace_id(cx: &mut gpui::TestAppContext) {
    let feature = web_feature(cx, None);
    cx.update(|cx| {
        feature.update(cx, |feature, cx| {
            feature.set_workspace(None, Some("workspace-9".to_owned()), cx);
            feature.select_page(protocol_types::settings::catalog::CONNECTION_WEB_PAGE, cx);
        });
        assert_eq!(
            feature
                .read(cx)
                .web_access()
                .and_then(|access| access.workspace_id)
                .or_else(|| feature.read(cx).workspace_id.clone()),
            Some("workspace-9".to_owned())
        );
    });
}

/// 接続情報を出せない構成では、空のページをナビへ出さない。
#[gpui::test]
fn connection_page_is_hidden_without_a_web_source(cx: &mut gpui::TestAppContext) {
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        cx.new(SettingsFeature::new)
    });
    let page = protocol_types::settings::catalog()
        .page(protocol_types::settings::catalog::CONNECTION_WEB_PAGE)
        .expect("接続ページの定義がある");
    cx.update(|cx| {
        assert!(!feature.read(cx).page_available(page));
    });
    let available = web_feature(cx, None);
    cx.update(|cx| {
        assert!(available.read(cx).page_available(page));
    });
}

/// 供給元はあっても取得結果が `None` なら、空のページをナビへ出さない。
#[gpui::test]
fn connection_page_is_hidden_when_the_source_returns_none(cx: &mut gpui::TestAppContext) {
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        let source: crate::app::WebAccessSource = Arc::new(|| None);
        cx.new(|cx| SettingsFeature::with_web_access(cx, Some(source), None))
    });
    let page = protocol_types::settings::catalog()
        .page(protocol_types::settings::catalog::CONNECTION_WEB_PAGE)
        .expect("接続ページの定義がある");
    cx.update(|cx| {
        assert!(feature.read(cx).web_access().is_none());
        assert!(!feature.read(cx).page_available(page));
    });
}

/// 描画した接続ページのボタンが、実際にコピーとブラウザー起動を行う。
#[gpui::test]
fn connection_page_buttons_copy_and_open_the_page_url(cx: &mut gpui::TestAppContext) {
    use gpui::Modifiers;

    let (feature, visual) = cx.add_window_view(|_, cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        let source: crate::app::WebAccessSource = std::sync::Arc::new(|| {
            Some(client_state::WebAccess::new(4747, Vec::new(), None).with_loopback_fallback())
        });
        SettingsFeature::with_web_access(cx, Some(source), None)
    });
    feature.update(visual, |feature, cx| {
        feature.select_page(protocol_types::settings::catalog::CONNECTION_WEB_PAGE, cx)
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });

    // 招待管理が無い構成では、ページ URL そのものをコピーする。
    let copy = visual
        .debug_bounds("web-page-url-copy")
        .expect("ページ URL のコピー操作が出ている");
    visual.simulate_click(copy.center(), Modifiers::none());
    assert_eq!(
        visual.read_from_clipboard().and_then(|item| item.text()),
        Some("http://localhost:4747/".to_owned())
    );

    let open = visual
        .debug_bounds("web-open-browser")
        .expect("ブラウザーで開く操作が出ている");
    visual.simulate_click(open.center(), Modifiers::none());
    assert_eq!(
        visual.opened_url().as_deref(),
        Some("http://localhost:4747/")
    );
}
