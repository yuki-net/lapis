use crate::settings::definition::{
    FeaturePage, PAGE_FEATURE_TERMINAL, PAGE_VIEW_TERMINAL_GRID, PageAction, PageAvailability,
    PageProvider, SettingCategory, SettingGroup, SettingPage, SettingPageContent,
};

pub(super) fn categories() -> Vec<SettingCategory> {
    vec![
        SettingCategory {
            id: "appearance",
            label: "settings.category.appearance",
            groups: &[SettingGroup {
                id: "appearance.colors",
                label: "settings.group.appearance.colors",
                pages: &["appearance.theme", "appearance.syntax"],
            }],
        },
        SettingCategory {
            id: "terminal",
            label: "settings.category.terminal",
            groups: &[
                SettingGroup {
                    id: "terminal.presentation",
                    label: "settings.group.terminal.presentation",
                    pages: &["terminal.font"],
                },
                SettingGroup {
                    id: "terminal.launch",
                    label: "settings.group.terminal.startup",
                    pages: &["terminal.startup"],
                },
            ],
        },
        SettingCategory {
            id: "language",
            label: "settings.category.language",
            groups: &[SettingGroup {
                id: "language.display",
                label: "settings.group.language.display",
                pages: &["language.locale"],
            }],
        },
        // 接続ページはカタログの葉として並べ、画面側が現在の接続情報を表示する。
        SettingCategory {
            id: "connection",
            label: "settings.category.connection",
            groups: &[SettingGroup {
                id: "connection.local",
                label: "settings.group.connection.web",
                pages: &["connection.web"],
            }],
        },
        SettingCategory {
            id: "update",
            label: "settings.category.update",
            groups: &[SettingGroup {
                id: "update.install",
                label: "settings.group.update.install",
                pages: &["update.channel"],
            }],
        },
    ]
}

pub(super) fn pages() -> Vec<SettingPage> {
    vec![
        SettingPage {
            id: "appearance.theme",
            category: Some("appearance"),
            group: Some("appearance.colors"),
            label: "settings.page.appearance.theme",
            description: Some("settings.page.appearance.theme.description"),
            content: SettingPageContent::Settings,
            availability: PageAvailability::Always,
            on_open: None,
        },
        SettingPage {
            id: "appearance.syntax",
            category: Some("appearance"),
            group: Some("appearance.colors"),
            label: "settings.page.appearance.syntax",
            description: Some("settings.page.appearance.syntax.description"),
            content: SettingPageContent::Settings,
            availability: PageAvailability::Always,
            on_open: None,
        },
        SettingPage {
            id: "terminal.font",
            category: Some("terminal"),
            group: Some("terminal.presentation"),
            label: "settings.page.terminal.font",
            description: None,
            content: SettingPageContent::Settings,
            availability: PageAvailability::UnlessFeatureViewActive {
                owner: PAGE_FEATURE_TERMINAL,
                content_type: PAGE_VIEW_TERMINAL_GRID,
            },
            on_open: None,
        },
        SettingPage {
            id: "terminal.startup",
            category: Some("terminal"),
            group: Some("terminal.launch"),
            label: "settings.page.terminal.startup",
            description: Some("settings.page.terminal.startup.description"),
            content: SettingPageContent::Settings,
            availability: PageAvailability::UnlessFeatureViewActive {
                owner: PAGE_FEATURE_TERMINAL,
                content_type: PAGE_VIEW_TERMINAL_GRID,
            },
            on_open: None,
        },
        SettingPage {
            id: "language.locale",
            category: Some("language"),
            group: Some("language.display"),
            label: "settings.page.language.locale",
            description: None,
            content: SettingPageContent::Settings,
            availability: PageAvailability::Always,
            on_open: None,
        },
        SettingPage {
            id: "connection.web",
            category: Some("connection"),
            group: Some("connection.local"),
            label: "settings.page.connection.web",
            description: Some("settings.page.connection.web.description"),
            content: SettingPageContent::Feature(FeaturePage::WebConnection),
            availability: PageAvailability::Provided {
                provider: PageProvider::WebAccess,
            },
            on_open: None,
        },
        SettingPage {
            id: "update.channel",
            category: Some("update"),
            group: Some("update.install"),
            label: "settings.page.update.channel",
            description: Some("settings.page.update.channel.description"),
            content: SettingPageContent::Settings,
            availability: PageAvailability::Always,
            on_open: None,
        },
        // 分類ツリーを持たない機能ページは、宣言順でナビ末尾へ並べる。
        SettingPage {
            id: "host.web",
            category: None,
            group: None,
            label: "settings.web.title",
            description: Some("settings.web.description"),
            content: SettingPageContent::Feature(FeaturePage::WebDevices),
            availability: PageAvailability::Provided {
                provider: PageProvider::WebControl,
            },
            on_open: Some(PageAction::RefreshWeb),
        },
        SettingPage {
            id: "extensions.settings",
            category: None,
            group: None,
            label: "settings.extensions.title",
            description: None,
            content: SettingPageContent::Feature(FeaturePage::Extensions),
            availability: PageAvailability::Provided {
                provider: PageProvider::ExtensionSettings,
            },
            on_open: None,
        },
    ]
}
