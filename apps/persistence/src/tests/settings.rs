use std::fs;

use protocol_types::settings::{SettingsDocument, SettingsRepository, SettingsScope};

use crate::LocalUserSettingsRepository;

#[test]
fn user_settings_repository_round_trips_values() {
    let directory = tempfile::tempdir().unwrap();
    let repository = LocalUserSettingsRepository::in_directory(directory.path());
    let mut document = SettingsDocument::empty(SettingsScope::User);
    document.insert(
        protocol_types::settings::UI_LOCALE,
        protocol_types::settings::SettingValue::text("ja-JP"),
    );
    document.insert(
        protocol_types::settings::UI_THEME,
        protocol_types::settings::SettingValue::text("snowfairy.white"),
    );
    document.insert(
        protocol_types::settings::UI_SYNTAX_THEME,
        protocol_types::settings::SettingValue::text("intellij-classic"),
    );
    document.insert(
        protocol_types::settings::TERMINAL_FONT_SIZE,
        protocol_types::settings::SettingValue::integer(15),
    );

    repository.save(&document).unwrap();

    assert_eq!(repository.load().unwrap(), document);
    assert!(directory.path().join("settings.json").is_file());
}

#[test]
fn legacy_settings_file_is_read_and_rewritten_in_the_new_format() {
    use client_state::SettingsSession;
    use protocol_types::settings::SyntaxTheme;
    let directory = tempfile::tempdir().unwrap();
    fs::write(
            directory.path().join("settings-v1.json"),
            r#"{"version":1,"locale":"ja-JP","theme":"snowfairy.dark","syntax_theme":"zed.one-dark","terminal_font_size":15}"#,
        )
        .unwrap();
    let repository =
        || std::sync::Arc::new(LocalUserSettingsRepository::in_directory(directory.path()));

    let session = SettingsSession::load(repository()).unwrap();
    assert_eq!(session.settings().syntax_theme(), Some(SyntaxTheme::Zed));
    assert_eq!(session.settings().locale().as_str(), "ja-JP");
    assert_eq!(session.settings().terminal_font_size(), Some(15));

    session.set_theme("snowfairy.white".into()).unwrap();
    let restarted = SettingsSession::load(repository()).unwrap();
    assert_eq!(restarted.settings().theme(), "snowfairy.white");
    assert_eq!(restarted.settings().syntax_theme(), Some(SyntaxTheme::Zed));

    let stored: serde_json::Value =
        serde_json::from_slice(&fs::read(directory.path().join("settings.json")).unwrap()).unwrap();
    assert_eq!(stored["version"], 2);
    assert_eq!(stored["scope"]["kind"], "user");
    assert_eq!(stored["values"]["ui.syntax-theme"], "zed");
    // 旧ファイルは残したまま読み替える。
    assert!(directory.path().join("settings-v1.json").is_file());
}

#[test]
fn unknown_version_is_rejected_instead_of_silently_reset() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.json");
    fs::write(&path, r#"{"version":9,"locale":"ja-JP"}"#).unwrap();
    let repository = LocalUserSettingsRepository::new(path);
    assert!(repository.load().is_err());
}
