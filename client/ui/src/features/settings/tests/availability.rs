use super::*;
use crate::features::settings::active_extension_views;
use protocol_types::settings::{PAGE_FEATURE_TERMINAL, PAGE_VIEW_TERMINAL_GRID, PageAvailability};

fn view_session(
    content_type: &str,
    active: bool,
) -> (
    client_state::ExtensionContributionSession,
    client_state::ExtensionContributionSnapshot,
) {
    let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
    let session = settings.extension_contributions();
    let generation = session.begin_reload();
    session
        .apply(
            generation,
            serde_json::from_value(serde_json::json!({
                "extensions": [{
                    "id": "snowfairy.terminal",
                    "version": "1.0.0",
                    "installed": true,
                    "enabled": true,
                    "active": active,
                }],
                "contributions": [{
                    "extension_id": "snowfairy.terminal",
                    "declaration": {
                        "schema": 1,
                        "translations": [{
                            "target": "snowfairy.terminal",
                            "locale": "en-US",
                            "messages": {"terminal.title": "Terminal"},
                        }],
                    },
                    "views": {
                        "schema": 1,
                        "views": [{
                            "id": "snowfairy.terminal.view",
                            "content_type": content_type,
                            "title": "terminal.title",
                            "default_zone": "bottom",
                        }],
                    },
                }],
            }))
            .unwrap(),
        )
        .unwrap();
    let snapshot = session.snapshot().expect("snapshot がある");
    (session, snapshot)
}

#[test]
fn active_extension_views_keep_owner_and_content_type() {
    let (_session, snapshot) = view_session(PAGE_VIEW_TERMINAL_GRID, true);
    let views = active_extension_views(Some(&snapshot));
    assert!(views.contains(&(
        PAGE_FEATURE_TERMINAL.to_owned(),
        PAGE_VIEW_TERMINAL_GRID.to_owned()
    )));

    let (_session, inactive) = view_session(PAGE_VIEW_TERMINAL_GRID, false);
    assert!(active_extension_views(Some(&inactive)).is_empty());

    let (_session, other) = view_session("other.grid", true);
    assert!(
        active_extension_views(Some(&other))
            .contains(&(PAGE_FEATURE_TERMINAL.to_owned(), "other.grid".to_owned()))
    );
}

/// 同じ拡張が Terminal View 以外だけを出している場合は、組み込み Terminal 設定を残す。
#[gpui::test]
fn terminal_pages_remain_when_the_active_owner_has_no_terminal_view(cx: &mut gpui::TestAppContext) {
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        cx.new(SettingsFeature::new)
    });
    let (_session, other) = view_session("other.grid", true);
    feature.update(cx, |feature, _| {
        feature.set_active_extension_views(active_extension_views(Some(&other)))
    });
    cx.update(|cx| {
        let pages = feature.read(cx).visible_pages();
        assert!(pages.contains(&"terminal.font"));
        assert!(pages.contains(&"terminal.startup"));
    });

    let (_session, terminal) = view_session(PAGE_VIEW_TERMINAL_GRID, true);
    feature.update(cx, |feature, _| {
        feature.set_active_extension_views(active_extension_views(Some(&terminal)))
    });
    cx.update(|cx| {
        let pages = feature.read(cx).visible_pages();
        assert!(!pages.contains(&"terminal.font"));
        assert!(!pages.contains(&"terminal.startup"));
    });
}

/// 宣言された供給元はすべて評価器の網羅 match で解決できる。
#[gpui::test]
fn every_page_provider_resolves_through_the_evaluator(cx: &mut gpui::TestAppContext) {
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        cx.new(SettingsFeature::new)
    });
    let catalog = protocol_types::settings::catalog();
    cx.update(|cx| {
        for provider in protocol_types::settings::PageProvider::ALL {
            let page = catalog
                .pages()
                .iter()
                .find(|page| {
                    page.availability
                        == PageAvailability::Provided {
                            provider: *provider,
                        }
                })
                .unwrap_or_else(|| panic!("供給元 {provider:?} を参照するページがありません"));
            let _ = feature.read(cx).page_available(page);
        }
    });
}

/// host.web の検索語は title / description / 操作ラベルを同じ haystack で照合する。
#[gpui::test]
fn host_web_search_spans_title_description_and_actions(cx: &mut gpui::TestAppContext) {
    let control: Arc<dyn WebAccessControl> = Arc::new(TestWeb::default());
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        cx.new(|cx| SettingsFeature::with_web_access(cx, None, Some(control)))
    });
    for query in ["web devices", "snowfairy"] {
        feature.update(cx, |feature, _| feature.query = query.to_owned());
        cx.update(|cx| {
            assert!(
                feature.read(cx).visible_pages().contains(&"host.web"),
                "検索語 {query} で host.web が残る"
            );
        });
    }
}

/// 分類を持たないページは host.web、extensions.settings の順でナビ末尾に並ぶ。
#[gpui::test]
fn appended_pages_keep_the_declared_order(cx: &mut gpui::TestAppContext) {
    let control: Arc<dyn WebAccessControl> = Arc::new(TestWeb::default());
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        let feature = cx.new(|cx| SettingsFeature::with_web_access(cx, None, Some(control)));
        let (session, _) = view_session(PAGE_VIEW_TERMINAL_GRID, true);
        feature.update(cx, |feature, cx| {
            feature.set_extension_contributions(Some(session), cx)
        });
        feature
    });
    cx.update(|cx| {
        let pages = feature.read(cx).visible_pages();
        assert_eq!(
            &pages[pages.len().saturating_sub(2)..],
            &["host.web", "extensions.settings"]
        );
    });
}
