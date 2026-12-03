use super::*;

#[test]
fn setting_theme_rolls_back_when_persistence_fails() {
    let repository = Arc::new(FailingSettingsRepository(Mutex::new(
        protocol_types::settings::SettingsDocument::empty(SettingsScope::User),
    )));
    let settings = SettingsSession::load(repository).unwrap();

    assert!(settings.set_theme("snowfairy.white".to_owned()).is_err());
    assert_eq!(settings.settings().theme(), "snowfairy.dark");
    assert!(
        settings
            .set_syntax_theme(Some(protocol_types::settings::SyntaxTheme::Zed))
            .is_err()
    );
    assert_eq!(
        settings.settings().syntax_theme(),
        Some(protocol_types::settings::SyntaxTheme::Snowfairy)
    );
}

#[test]
fn terminal_appearance_is_saved_in_one_update() {
    #[derive(Default)]
    struct CountingSettingsRepository {
        document: Mutex<Option<protocol_types::settings::SettingsDocument>>,
        saves: std::sync::atomic::AtomicUsize,
    }

    impl SettingsRepository for CountingSettingsRepository {
        fn load(&self) -> Result<protocol_types::settings::SettingsDocument, SettingsError> {
            Ok(self.document.lock().unwrap().clone().unwrap_or_else(|| {
                protocol_types::settings::SettingsDocument::empty(SettingsScope::User)
            }))
        }

        fn save(
            &self,
            document: &protocol_types::settings::SettingsDocument,
        ) -> Result<(), SettingsError> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            *self.document.lock().unwrap() = Some(document.clone());
            Ok(())
        }
    }

    let repository = Arc::new(CountingSettingsRepository::default());
    let settings = SettingsSession::load(repository.clone()).unwrap();
    settings
        .set_terminal_appearance(
            Some("Menlo".into()),
            Some(15),
            Some(140),
            Some(protocol_types::settings::TerminalCaretShape::Bar),
        )
        .unwrap();
    assert_eq!(repository.saves.load(Ordering::SeqCst), 1);
    let values = settings.settings();
    assert_eq!(values.terminal_font_family().as_deref(), Some("Menlo"));
    assert_eq!(values.terminal_font_size(), Some(15));
    assert_eq!(values.terminal_line_height_percent(), Some(140));
    assert_eq!(
        values.terminal_caret_shape(),
        Some(protocol_types::settings::TerminalCaretShape::Bar)
    );
}
