use super::*;
use protocol_types::settings::{PageAvailability, PageProvider, SettingPage};
use std::collections::BTreeSet;

/// 稼働中の View を (owner, content_type) で集める。
///
/// 所有者だけで判定すると、同じ拡張が別の View を出しただけで組み込みページが
/// 消える。ページの表示条件は View の種類まで含めて評価する。
pub(crate) fn active_extension_views(
    snapshot: Option<&client_state::ExtensionContributionSnapshot>,
) -> BTreeSet<(String, String)> {
    snapshot
        .map(|snapshot| {
            snapshot
                .active_views()
                .map(|(owner, view)| (owner.to_owned(), view.content_type.clone()))
                .collect()
        })
        .unwrap_or_default()
}

impl SettingsFeature {
    /// ページの表示可否は宣言だけから決める。ページ ID は見ない。
    pub(super) fn page_available(&self, page: &SettingPage) -> bool {
        match page.availability {
            PageAvailability::Always => true,
            PageAvailability::UnlessFeatureViewActive {
                owner,
                content_type,
            } => !self
                .active_extension_views
                .iter()
                .any(|(active_owner, active_content)| {
                    active_owner == owner && active_content == content_type
                }),
            PageAvailability::Provided { provider } => self.page_provider_available(provider),
        }
    }

    /// 供給元の種類から、この起動構成で実際に使えるかを引く。
    fn page_provider_available(&self, provider: PageProvider) -> bool {
        match provider {
            PageProvider::WebAccess => self.web_access().is_some(),
            PageProvider::WebControl => self.web.is_some(),
            PageProvider::ExtensionSettings => self.extension_settings_available(),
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

    /// 稼働中の View を受け取る。ページ側は宣言の owner と content_type を集合で引くだけにする。
    pub(crate) fn set_active_extension_views(
        &mut self,
        views: impl IntoIterator<Item = (String, String)>,
    ) {
        self.active_extension_views = views.into_iter().collect::<BTreeSet<_>>();
    }
}
