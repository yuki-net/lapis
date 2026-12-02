//! 拡張の目録が Host のデータ領域から読まれ、再起動でも保たれることを確認する。

#[path = "extensions/catalog.rs"]
mod catalog;
#[path = "extensions/contributions.rs"]
mod contributions;
#[path = "extensions/install.rs"]
mod install;
#[path = "extensions/support.rs"]
mod support;
