//! UI で使うローカライザの再公開。
//!
//! 言語パックと文字列解決は `localization` が所有する。ここには
//! GPUI の描画コードだけを置く。
pub use protocol_types::localization::{LocaleId, Localizer, MessageId};
