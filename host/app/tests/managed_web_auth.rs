//! managed Host の Web 向け認証（招待・ペアリング・端末失効）と、別プロセスの
//! Web ページからの直接接続を検証する。

#[path = "managed_web_auth/browser.rs"]
mod browser;
#[path = "managed_web_auth/pairing.rs"]
mod pairing;
#[path = "managed_web_auth/support.rs"]
mod support;
