use std::sync::OnceLock;

use crate::settings::definition::DefinitionCatalog;
use crate::settings::scope::ScopeKind;

mod definitions;
mod options;
mod pages;
#[cfg(test)]
mod tests;

use options::{caret_options, syntax_options, update_mode_options, update_source_options};
use pages::{categories, pages};

const USER: &[ScopeKind] = &[ScopeKind::User];
const USER_HOST_PROJECT_SHARED: &[ScopeKind] =
    &[ScopeKind::User, ScopeKind::Host, ScopeKind::ProjectShared];
const ALL_SCOPES: &[ScopeKind] = &[
    ScopeKind::User,
    ScopeKind::Host,
    ScopeKind::ProjectShared,
    ScopeKind::ProjectLocal,
];

static CATALOG: OnceLock<DefinitionCatalog> = OnceLock::new();

/// Web 接続情報を表示するページ。ページ URL の保存値だけを持つ。
pub const CONNECTION_WEB_PAGE: &str = "connection.web";

/// 定義データはプロセスで1つだけ構築する。
pub fn catalog() -> &'static DefinitionCatalog {
    CATALOG.get_or_init(build)
}

fn build() -> DefinitionCatalog {
    let catalog = DefinitionCatalog::new(categories(), pages(), definitions::settings());
    catalog
        .validate()
        .expect("設定定義データの整合性が保たれていません");
    catalog
}
