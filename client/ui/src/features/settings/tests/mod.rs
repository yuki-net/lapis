use super::*;
use crate::features::settings_coordinator::SettingsCoordinator;
use client_state::{HostDevice, WebAccessControl};
use client_ui_kit::theme;
use gpui::px;
use protocol_types::extension_ui::ThemeId;
use protocol_types::settings::{
    SettingValue, SettingsDocument, SettingsError, SettingsRepository, SettingsScope, SyntaxTheme,
};
use std::path::PathBuf;
use std::sync::Arc;

struct MemorySettings;

impl SettingsRepository for MemorySettings {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        Ok(SettingsDocument::empty(SettingsScope::User))
    }
    fn save(&self, _: &SettingsDocument) -> Result<(), SettingsError> {
        Ok(())
    }
}

fn wait_for_settings(cx: &mut gpui::TestAppContext) {
    let coordinator = cx.update(|cx| SettingsCoordinator::shared(cx));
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
}
/// 招待は渡されたページ URL に fragment を付けて返す。受け取ったページ URL を記録する。
#[derive(Default)]
struct TestWeb(std::sync::Mutex<Vec<String>>);
impl WebAccessControl for TestWeb {
    fn invite(
        &self,
        _: &std::path::Path,
        page_url: &str,
    ) -> Result<zeroize::Zeroizing<String>, String> {
        self.0.lock().unwrap().push(page_url.to_owned());
        Ok(zeroize::Zeroizing::new(format!(
            "{page_url}#/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256={}&token={}",
            "0".repeat(64),
            "ab".repeat(32)
        )))
    }
    fn devices(&self, _: &std::path::Path) -> Result<Vec<HostDevice>, String> {
        Ok(Vec::new())
    }
    fn revoke(&self, _: &std::path::Path, _: &str) -> Result<(), String> {
        Ok(())
    }
}
fn web_feature(
    cx: &mut gpui::TestAppContext,
    workspace_id: Option<String>,
) -> gpui::Entity<SettingsFeature> {
    cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        let settings = client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap();
        SettingsCoordinator::init(settings, cx);
        let source: crate::app::WebAccessSource = Arc::new(move || {
            Some(
                client_state::WebAccess::new(4747, Vec::new(), workspace_id.clone())
                    .with_loopback_fallback(),
            )
        });
        cx.new(|cx| SettingsFeature::with_web_access(cx, Some(source), None))
    })
}

mod availability;
mod extensions_a;
mod extensions_b;
mod shared;
mod update_connection;
mod web;
