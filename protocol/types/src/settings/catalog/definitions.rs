use crate::settings::definition::{
    OptionSource, SettingControl, SettingDefinition, TERMINAL_CARET_SHAPE,
    TERMINAL_DEFAULT_PROFILE, TERMINAL_FONT_FAMILY, TERMINAL_FONT_SIZE, TERMINAL_LINE_HEIGHT,
    UI_LOCALE, UI_SYNTAX_THEME, UI_THEME, UPDATE_MODE, UPDATE_SOURCE, UPDATE_SOURCE_LOCATION,
};
use crate::settings::scope::ScopeKind;
use crate::settings::syntax::SyntaxTheme;
use crate::settings::update::{UpdateMode, UpdateSource};
use crate::settings::value::{SettingValue, ValueKind};

use super::{
    ALL_SCOPES, USER, USER_HOST_PROJECT_SHARED, caret_options, syntax_options, update_mode_options,
    update_source_options,
};

pub(super) fn settings() -> Vec<SettingDefinition> {
    vec![
        SettingDefinition {
            key: UI_THEME,
            page: "appearance.theme",
            label: "settings.field.ui-theme",
            description: None,
            control: SettingControl::Choice(OptionSource::Themes),
            value_kind: ValueKind::Text,
            scopes: USER_HOST_PROJECT_SHARED,
            default: Some(SettingValue::text("snowfairy.dark")),
        },
        SettingDefinition {
            key: UI_SYNTAX_THEME,
            page: "appearance.syntax",
            label: "settings.field.ui-syntax-theme",
            description: Some("settings.field.ui-syntax-theme.description"),
            control: SettingControl::Choice(OptionSource::Values(syntax_options())),
            value_kind: ValueKind::Text,
            scopes: &[ScopeKind::User, ScopeKind::ProjectShared],
            default: Some(SettingValue::text(SyntaxTheme::Snowfairy.as_id())),
        },
        SettingDefinition {
            key: TERMINAL_FONT_FAMILY,
            page: "terminal.font",
            label: "settings.field.terminal-font",
            description: None,
            control: SettingControl::Choice(OptionSource::Provided),
            value_kind: ValueKind::Text,
            scopes: ALL_SCOPES,
            default: None,
        },
        SettingDefinition {
            key: TERMINAL_FONT_SIZE,
            page: "terminal.font",
            label: "settings.field.terminal-size",
            description: None,
            control: SettingControl::Choice(OptionSource::Provided),
            value_kind: ValueKind::Integer,
            scopes: ALL_SCOPES,
            default: None,
        },
        SettingDefinition {
            key: TERMINAL_LINE_HEIGHT,
            page: "terminal.font",
            label: "settings.field.terminal-line-height",
            description: None,
            control: SettingControl::Choice(OptionSource::Provided),
            value_kind: ValueKind::Integer,
            scopes: ALL_SCOPES,
            default: None,
        },
        SettingDefinition {
            key: TERMINAL_CARET_SHAPE,
            page: "terminal.font",
            label: "settings.field.terminal-caret",
            description: None,
            control: SettingControl::Choice(OptionSource::Values(caret_options())),
            value_kind: ValueKind::Text,
            scopes: ALL_SCOPES,
            default: None,
        },
        SettingDefinition {
            key: TERMINAL_DEFAULT_PROFILE,
            page: "terminal.startup",
            label: "settings.field.terminal-default-profile",
            description: Some("settings.field.terminal-default-profile.description"),
            control: SettingControl::Choice(OptionSource::Provided),
            value_kind: ValueKind::Text,
            scopes: ALL_SCOPES,
            default: None,
        },
        SettingDefinition {
            key: UI_LOCALE,
            page: "language.locale",
            label: "settings.field.ui-locale",
            description: None,
            control: SettingControl::Choice(OptionSource::Locales),
            value_kind: ValueKind::Text,
            scopes: USER,
            default: Some(SettingValue::text("en-US")),
        },
        SettingDefinition {
            key: UPDATE_MODE,
            page: "update.channel",
            label: "settings.field.update-mode",
            description: Some("settings.field.update-mode.description"),
            control: SettingControl::Choice(OptionSource::Values(update_mode_options())),
            value_kind: ValueKind::Text,
            scopes: USER,
            default: Some(SettingValue::text(UpdateMode::Auto.as_id())),
        },
        SettingDefinition {
            key: UPDATE_SOURCE,
            page: "update.channel",
            label: "settings.field.update-source",
            description: Some("settings.field.update-source.description"),
            control: SettingControl::Choice(OptionSource::Values(update_source_options())),
            value_kind: ValueKind::Text,
            scopes: USER,
            default: Some(SettingValue::text(UpdateSource::Github.as_id())),
        },
        SettingDefinition {
            key: UPDATE_SOURCE_LOCATION,
            page: "update.channel",
            label: "settings.field.update-source-location",
            description: Some("settings.field.update-source-location.description"),
            control: SettingControl::Text,
            value_kind: ValueKind::Text,
            scopes: USER,
            default: None,
        },
    ]
}
