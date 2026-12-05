//! Web の Git 拡張接続。ブラウザーには同期で Host の応答を待つ手段が無いため、
//! 読み取り結果を先に取り込み、同期 port は cache から返す。

#[cfg(any(target_arch = "wasm32", test))]
mod bridge;
#[cfg(target_arch = "wasm32")]
pub(crate) mod host;
