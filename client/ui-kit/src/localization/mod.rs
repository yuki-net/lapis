//! 本体の表示言語データと Localizer を所有する。
//!
//! 言語コード・メッセージキー・現在言語とフォールバックの公開契約は
//! `protocol-types` が持ち、ここでは同梱文言とその解決だけを扱う。

mod bundled;
mod localizer;

pub use localizer::Localizer;
pub use protocol_types::localization::{
    ActiveLocale, LocaleId, LocalePack, LocalePackError, LocalePackManifest, MessageId,
};
