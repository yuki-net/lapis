//! `.snowfairy` package の読み込み。正常系と、非互換・署名不正の package が読み込まれないことを
//! 確かめる。
//!
//! fixture の package は test 内で Ed25519 署名して作る。repository の署名鍵を持たない
//! ため、公開鍵 registry も test の鍵で作る。

#[path = "package/bundled.rs"]
mod bundled;
#[path = "package/capabilities.rs"]
mod capabilities;
#[path = "package/catalog.rs"]
mod catalog;
#[path = "package/errors.rs"]
mod errors;
#[path = "package/external.rs"]
mod external;
#[path = "package/journal.rs"]
mod journal;
#[path = "package/support.rs"]
mod support;
#[path = "package/verify.rs"]
mod verify;
