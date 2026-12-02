use super::*;
use std::collections::BTreeSet;
use types::settings::{
    PAGE_PROVIDER_EXTENSION_SETTINGS, PAGE_PROVIDER_WEB_ACCESS, PAGE_PROVIDER_WEB_CONTROL,
    PageAvailability, SettingPage,
};

impl SettingsFeature {
    /// ページの表示可否は宣言だけから決める。ページ ID は見ない。
    pub(super) fn page_available(&self, page: &SettingPage) -> bool {
        match page.availability {
            PageAvailability::Always => true,
            PageAvailability::UnlessFeatureActive { feature } => {
                !self.active_extension_features.contains(feature)
            }
            PageAvailability::Provided { provider } => self.page_provider_available(provider),
        }
    }

    /// 供給元の ID から、この起動構成で実際に使えるかを引く。
    fn page_provider_available(&self, provider: &str) -> bool {
        match provider {
            PAGE_PROVIDER_WEB_ACCESS => self.web_access().is_some(),
            PAGE_PROVIDER_WEB_CONTROL => self.web.is_some(),
            PAGE_PROVIDER_EXTENSION_SETTINGS => self.extension_settings_available(),
            // 定義データの validate を通った供給元だけがここへ来る。
            _ => false,
        }
    }

    /// 拡張一覧か拡張設定のどちらかが存在すれば、拡張設定ページを出す。
    fn extension_settings_available(&self) -> bool {
        let has_extension = self
            .extension
            .as_ref()
            .and_then(|session| session.snapshot())
            .is_some_and(|snapshot| !snapshot.extensions().is_empty());
        has_extension || !self.extension_rows().is_empty()
    }

    /// 稼働中の機能 ID を受け取る。ページ側は feature 名を集合で引くだけにする。
    pub(crate) fn set_active_extension_features(
        &mut self,
        features: impl IntoIterator<Item = String>,
    ) {
        self.active_extension_features = features.into_iter().collect::<BTreeSet<_>>();
    }
}
