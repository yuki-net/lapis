//! 現在言語と未訳時のフォールバック規則の公開契約。
//! アプリ固有の文言データは持たない（`client-ui-kit` が所有する）。

use crate::localization::{LocaleId, MessageId};

/// 未訳時に落とす既定言語。
pub const FALLBACK_LOCALE: &str = "en-US";

/// アプリが現在言語を拡張へ公開するための契約。
///
/// 拡張は自分の言語パックを保持し、この現在言語コードで解決する。
pub trait ActiveLocale {
    fn active_locale(&self) -> &LocaleId;
}

/// 選択言語 → 既定言語 → メッセージ ID の順に解決する共通規則。
///
/// `lookup` は呼び出し側の言語パックから文言を引く処理を渡す。
/// パックの所有場所を決めずに、本体と拡張が同じ規則を共有できる。
pub fn resolve_with_fallback<'a>(
    active: &LocaleId,
    fallback: &LocaleId,
    message: &MessageId,
    lookup: impl Fn(&LocaleId, &MessageId) -> Option<&'a str>,
) -> String {
    lookup(active, message)
        .or_else(|| lookup(fallback, message))
        .unwrap_or_else(|| message.as_str())
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_resolves_selected_locale_then_default_then_id() {
        let en = LocaleId::new("en-US");
        let ja = LocaleId::new("ja-JP");
        let entries = [
            (&en, "greeting", "Hello"),
            (&en, "only-en", "Only English"),
            (&ja, "greeting", "こんにちは"),
        ];
        let lookup = |locale: &LocaleId, message: &MessageId| {
            entries
                .iter()
                .find(|(id, key, _)| *id == locale && *key == message.as_str())
                .map(|(_, _, value)| *value)
        };
        let message = |key: &str| MessageId::new(key);

        assert_eq!(
            resolve_with_fallback(&ja, &en, &message("greeting"), lookup),
            "こんにちは"
        );
        assert_eq!(
            resolve_with_fallback(&ja, &en, &message("only-en"), lookup),
            "Only English"
        );
        assert_eq!(
            resolve_with_fallback(&ja, &en, &message("missing"), lookup),
            "missing"
        );
    }
}
