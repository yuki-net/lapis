//! SettingsCoordinator と SettingsFeature の連携。
//!
//! coordinator と feature を同じテストで扱うため、coordinator の crate ではなく
//! client-ui 側で検証する。

use super::SettingsFeature;
use crate::features::settings_coordinator::SettingsCoordinator;
use client_ui_kit::theme;
use gpui::AppContext;
use protocol_types::extension_ui::ThemeId;
use protocol_types::settings::{
    SettingValue, SettingsDocument, SettingsError, SettingsRepository, SettingsScope, UI_THEME,
};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Repository {
    saved: Mutex<Vec<SettingsDocument>>,
}

impl SettingsRepository for Repository {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        Ok(SettingsDocument::empty(SettingsScope::User))
    }

    fn save(&self, value: &SettingsDocument) -> Result<(), SettingsError> {
        self.saved.lock().unwrap().push(value.clone());
        Ok(())
    }
}

fn stored_theme(document: &SettingsDocument) -> Option<&str> {
    document.get(UI_THEME).and_then(SettingValue::as_text)
}

#[gpui::test]
fn pending_save_survives_feature_release(cx: &mut gpui::TestAppContext) {
    let repository = Arc::new(Repository::default());
    let coordinator = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(repository.clone()).unwrap(),
            cx,
        );
        SettingsCoordinator::shared(cx)
    });
    cx.update(|cx| {
        let feature = cx.new(SettingsFeature::new);
        feature.update(cx, |feature, cx| {
            feature.choose(UI_THEME, SettingValue::text("snowfairy.white"), cx);
        });
        drop(feature);
    });
    let deadline = crate::time::Instant::now() + std::time::Duration::from_secs(3);
    while cx.update(|cx| !coordinator.read(cx).test_is_idle()) {
        assert!(
            crate::time::Instant::now() < deadline,
            "settings queue did not drain"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::yield_now();
    }
    assert_eq!(
        stored_theme(repository.saved.lock().unwrap().last().unwrap()),
        Some("snowfairy.white")
    );
    // drain 後は pending が無いため、values は保存済みの実効値と一致する。
    cx.update(|cx| assert_eq!(coordinator.read(cx).values.theme(), "snowfairy.white"));
}
