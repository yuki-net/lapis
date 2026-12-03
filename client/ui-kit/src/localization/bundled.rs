//! アプリ本体が同梱する表示言語データ。
//! プロトコル層には置かず、画面表示に使うこのクレートだけが埋め込む。

use crate::localization::LocalePack;

pub(crate) fn packs() -> [LocalePack; 2] {
    [
        LocalePack::from_json(
            include_str!("../../../../assets/locales/en-US/manifest.json"),
            &[include_str!(
                "../../../../assets/locales/en-US/messages/common.json"
            )],
        ),
        LocalePack::from_json(
            include_str!("../../../../assets/locales/ja-JP/manifest.json"),
            &[include_str!(
                "../../../../assets/locales/ja-JP/messages/common.json"
            )],
        ),
    ]
    .map(|pack| pack.expect("bundled locale pack must be valid"))
}
