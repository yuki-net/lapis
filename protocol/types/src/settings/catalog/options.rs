use crate::settings::syntax::{SyntaxTheme, TerminalCaretShape};
use crate::settings::update::{UpdateMode, UpdateSource};
use crate::settings::value::{Label, SettingOption, SettingValue};

pub(super) fn update_mode_options() -> Vec<SettingOption> {
    [
        (UpdateMode::Auto, "settings.update-mode.auto"),
        (UpdateMode::Notify, "settings.update-mode.notify"),
        (UpdateMode::Off, "settings.update-mode.off"),
    ]
    .into_iter()
    .map(|(mode, key)| SettingOption::with_label(SettingValue::text(mode.as_id()), Label::Key(key)))
    .collect()
}

pub(super) fn update_source_options() -> Vec<SettingOption> {
    [
        (UpdateSource::Github, "settings.update-source.github"),
        (UpdateSource::Local, "settings.update-source.local"),
        (UpdateSource::Server, "settings.update-source.server"),
    ]
    .into_iter()
    .map(|(source, key)| {
        SettingOption::with_label(SettingValue::text(source.as_id()), Label::Key(key))
    })
    .collect()
}

pub(super) fn syntax_options() -> Vec<SettingOption> {
    [
        (SyntaxTheme::Snowfairy, "Snowfairy"),
        (SyntaxTheme::VsCode, "VS Code"),
        (SyntaxTheme::Zed, "Zed"),
        (SyntaxTheme::Intellij, "IntelliJ (New)"),
        (SyntaxTheme::IntellijClassic, "IntelliJ (Classic / Darcula)"),
    ]
    .into_iter()
    .map(|(theme, name)| {
        SettingOption::with_label(SettingValue::text(theme.as_id()), Label::Literal(name))
    })
    .collect()
}

pub(super) fn caret_options() -> Vec<SettingOption> {
    [
        (TerminalCaretShape::Block, "settings.terminal-caret.block"),
        (TerminalCaretShape::Bar, "settings.terminal-caret.bar"),
        (
            TerminalCaretShape::Underline,
            "settings.terminal-caret.underline",
        ),
    ]
    .into_iter()
    .map(|(shape, key)| {
        SettingOption::with_label(SettingValue::text(shape.as_id()), Label::Key(key))
    })
    .collect()
}
