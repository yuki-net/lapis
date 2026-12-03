use super::*;
use crate::settings::definition::{
    FeaturePage, PAGE_FEATURE_TERMINAL, PAGE_VIEW_TERMINAL_GRID, PageAction, PageAvailability,
    PageProvider, SettingPage, SettingPageContent,
};
use crate::settings::definition::{
    OptionSource, SettingControl, TERMINAL_CARET_SHAPE, TERMINAL_DEFAULT_PROFILE,
    TERMINAL_FONT_FAMILY, TERMINAL_FONT_SIZE, TERMINAL_LINE_HEIGHT, UI_LOCALE, UI_SYNTAX_THEME,
    UI_THEME, UPDATE_MODE, UPDATE_SOURCE, UPDATE_SOURCE_LOCATION, WEB_PAGE_URL,
};
use crate::settings::update::{UpdateMode, UpdateSource};
use crate::settings::value::SettingValue;
use crate::settings::value::ValueKind;

#[test]
fn catalog_is_consistent() {
    assert_eq!(catalog().validate(), Ok(()));
}

#[test]
fn every_page_is_reachable_from_the_navigation_or_declared_as_appended() {
    let catalog = catalog();
    let mut reachable = catalog
        .categories()
        .iter()
        .flat_map(|category| category.groups.iter())
        .flat_map(|group| group.pages.iter())
        .copied()
        .chain(catalog.appended_pages().map(|page| page.id))
        .collect::<Vec<_>>();
    reachable.sort_unstable();
    let mut pages = catalog
        .pages()
        .iter()
        .map(|page| page.id)
        .collect::<Vec<_>>();
    pages.sort_unstable();
    assert_eq!(reachable, pages);
}

#[test]
fn every_parent_row_is_classification_only() {
    let catalog = catalog();
    let page_ids = catalog
        .pages()
        .iter()
        .map(|page| page.id)
        .collect::<Vec<_>>();
    for definition in catalog.settings() {
        assert!(
            page_ids.contains(&definition.page),
            "設定 {} のページ {} は葉だけを指す",
            definition.key.as_str(),
            definition.page
        );
    }
    for category in catalog.categories() {
        assert!(!page_ids.contains(&category.id));
        for group in category.groups {
            assert!(!page_ids.contains(&group.id));
            for page in group.pages {
                assert!(
                    catalog
                        .page(page)
                        .is_some_and(|entry| entry.group == Some(group.id)),
                    "中間層 {} のページ {} が一致しない",
                    group.id,
                    page
                );
            }
        }
    }
}

#[test]
fn terminal_options_match_saved_value_types() {
    for (key, kind) in [
        (TERMINAL_FONT_FAMILY, ValueKind::Text),
        (TERMINAL_FONT_SIZE, ValueKind::Integer),
        (TERMINAL_LINE_HEIGHT, ValueKind::Integer),
        (TERMINAL_CARET_SHAPE, ValueKind::Text),
        (TERMINAL_DEFAULT_PROFILE, ValueKind::Text),
    ] {
        let definition = catalog().definition(key).expect("定義がある");
        assert_eq!(definition.value_kind, kind);
        assert!(definition.default.is_none());
    }
}

#[test]
fn scope_support_follows_the_issue_boundaries() {
    let scopes = |key| catalog().definition(key).unwrap().scopes;
    assert_eq!(scopes(UI_LOCALE), USER);
    assert_eq!(
        scopes(UI_SYNTAX_THEME),
        &[ScopeKind::User, ScopeKind::ProjectShared]
    );
    assert!(scopes(UI_THEME).contains(&ScopeKind::Host));
    assert!(!scopes(UI_THEME).contains(&ScopeKind::ProjectLocal));
    assert_eq!(scopes(TERMINAL_FONT_SIZE), ALL_SCOPES);
}

#[test]
fn default_terminal_profile_is_a_project_overridable_choice() {
    let definition = catalog()
        .definition(TERMINAL_DEFAULT_PROFILE)
        .expect("既定 Terminal profile の定義がある");
    assert_eq!(
        definition.control,
        SettingControl::Choice(OptionSource::Provided),
        "候補は Host が公開する profile から供給する"
    );
    assert_eq!(definition.page, "terminal.startup");
    assert_eq!(
        catalog().page("terminal.startup").map(|page| page.category),
        Some(Some("terminal"))
    );
}

#[test]
fn update_settings_are_user_only_choices_with_defaults() {
    for (key, expected) in [
        (UPDATE_MODE, UpdateMode::Auto.as_id()),
        (UPDATE_SOURCE, UpdateSource::Github.as_id()),
    ] {
        let definition = catalog().definition(key).expect("更新設定の定義がある");
        assert_eq!(definition.scopes, USER);
        assert_eq!(definition.page, "update.channel");
        assert_eq!(
            definition.default.as_ref().and_then(SettingValue::as_text),
            Some(expected)
        );
    }
    // 配布元の location は入力候補を持たず、取得元ごとに意味が変わる。
    let location = catalog()
        .definition(UPDATE_SOURCE_LOCATION)
        .expect("location の定義がある");
    assert!(location.default.is_none());
    assert_eq!(location.control, SettingControl::Text);
    assert_eq!(location.page, "update.channel");
}

#[test]
fn update_options_name_every_stored_value() {
    let options = |key| {
        let definition = catalog().definition(key).expect("定義がある");
        let SettingControl::Choice(OptionSource::Values(values)) = &definition.control else {
            panic!("固定候補の選択肢である");
        };
        values
            .iter()
            .filter_map(|option| option.value.as_text().map(ToOwned::to_owned))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        options(UPDATE_MODE),
        ["auto", "notify", "off"].map(ToOwned::to_owned)
    );
    assert_eq!(
        options(UPDATE_SOURCE),
        ["github", "local", "server"].map(ToOwned::to_owned)
    );
}

/// 接続ページはナビの葉として到達でき、保存値はページ URL だけが持つ。
#[test]
fn connection_page_is_a_feature_leaf_with_only_the_page_url_setting() {
    let catalog = catalog();
    let page = catalog.page(CONNECTION_WEB_PAGE).expect("接続ページがある");
    assert_eq!(
        page.content,
        SettingPageContent::Feature(FeaturePage::WebConnection)
    );
    assert_eq!(
        (page.category, page.group),
        (Some("connection"), Some("connection.local"))
    );
    assert_eq!(
        catalog
            .settings_of(CONNECTION_WEB_PAGE)
            .map(|definition| definition.key)
            .collect::<Vec<_>>(),
        vec![WEB_PAGE_URL]
    );
    let definition = catalog.definition(WEB_PAGE_URL).expect("定義がある");
    assert_eq!(definition.control, SettingControl::Text);
    assert_eq!(definition.scopes, USER);
    assert!(definition.default.is_none());
    assert!(
        catalog
            .categories()
            .iter()
            .flat_map(|category| category.groups.iter())
            .any(|group| group.pages.contains(&CONNECTION_WEB_PAGE)),
        "接続ページは分類ツリーの葉として並ぶ"
    );
}

#[test]
fn feature_pages_declare_their_availability_and_open_action() {
    let catalog = catalog();
    let terminal = catalog
        .page("terminal.font")
        .expect("terminal ページがある");
    assert_eq!(
        terminal.availability,
        PageAvailability::UnlessFeatureViewActive {
            owner: PAGE_FEATURE_TERMINAL,
            content_type: PAGE_VIEW_TERMINAL_GRID,
        }
    );
    let web = catalog.page("host.web").expect("Web 管理ページがある");
    assert_eq!(
        web.availability,
        PageAvailability::Provided {
            provider: PageProvider::WebControl
        }
    );
    assert_eq!(web.on_open, Some(PageAction::RefreshWeb));
    assert_eq!(web.category, None);
    assert_eq!(web.group, None);
}

#[test]
fn validate_rejects_unknown_availability_references() {
    let page = SettingPage {
        id: "test.page",
        availability: PageAvailability::UnlessFeatureViewActive {
            owner: "unknown.feature",
            content_type: PAGE_VIEW_TERMINAL_GRID,
        },
        ..catalog_appended_page()
    };
    let catalog = DefinitionCatalog::new(Vec::new(), vec![page], Vec::new());
    assert_eq!(
        catalog.validate(),
        Err("未知の機能を参照しています: test.page -> unknown.feature".to_owned())
    );

    let page = SettingPage {
        availability: PageAvailability::UnlessFeatureViewActive {
            owner: PAGE_FEATURE_TERMINAL,
            content_type: "unknown.view",
        },
        ..catalog_appended_page()
    };
    let catalog = DefinitionCatalog::new(Vec::new(), vec![page], Vec::new());
    assert_eq!(
        catalog.validate(),
        Err("未知の View を参照しています: test.page -> unknown.view".to_owned())
    );
}

fn catalog_appended_page() -> SettingPage {
    SettingPage {
        id: "test.page",
        category: None,
        group: None,
        label: "test.page",
        description: None,
        content: SettingPageContent::Feature(FeaturePage::Extensions),
        availability: PageAvailability::Always,
        on_open: None,
    }
}
