//! 言語コード・メッセージキー・解決規則の公開契約を担う。
//! UI・設定保存・取得元には依存せず、アプリ固有の文言データは持たない
//!（同梱文言と本体の Localizer は `client-ui-kit` が所有する）。

mod contract;
mod extension;
mod ids;
mod pack;

pub use contract::{ActiveLocale, FALLBACK_LOCALE, resolve_with_fallback};
pub use extension::{ExtensionLocalizationError, ExtensionLocalizations};
pub use ids::{LocaleId, MessageId};
pub use pack::{LocalePack, LocalePackError, LocalePackManifest};
