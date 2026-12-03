//! 設定の定義データ。UI はこのデータだけを入力に画面を組み立てる。

use crate::settings::scope::{ScopeKind, SettingsScope};
use crate::settings::value::{Label, SettingOption, SettingValue, ValueKind};

/// 設定キー。定義カタログに存在するキーだけが保存できる。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SettingKey(&'static str);

impl SettingKey {
    pub const fn new(key: &'static str) -> Self {
        Self(key)
    }

    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

pub const UI_THEME: SettingKey = SettingKey::new("ui.theme");
pub const UI_SYNTAX_THEME: SettingKey = SettingKey::new("ui.syntax-theme");
pub const UI_LOCALE: SettingKey = SettingKey::new("ui.locale");
pub const TERMINAL_FONT_FAMILY: SettingKey = SettingKey::new("terminal.font-family");
pub const TERMINAL_FONT_SIZE: SettingKey = SettingKey::new("terminal.font-size");
pub const TERMINAL_LINE_HEIGHT: SettingKey = SettingKey::new("terminal.line-height-percent");
pub const TERMINAL_CARET_SHAPE: SettingKey = SettingKey::new("terminal.caret-shape");
pub const TERMINAL_DEFAULT_PROFILE: SettingKey = SettingKey::new("terminal.default-profile");
pub const UPDATE_MODE: SettingKey = SettingKey::new("update.mode");
pub const UPDATE_SOURCE: SettingKey = SettingKey::new("update.source");
pub const UPDATE_SOURCE_LOCATION: SettingKey = SettingKey::new("update.source-location");
/// 別プロセスで起動した Web ページ（`snowfairy-web`）の URL。未設定なら既定ポートの loopback。
pub const WEB_PAGE_URL: SettingKey = SettingKey::new("web.page-url");

/// 選択候補の供給元。値そのものではなく、UI が所有する一覧を指す。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionSource {
    /// 定義データが持つ固定候補。
    Values(Vec<SettingOption>),
    /// 登録済みのUIテーマ。
    Themes,
    /// 対応ロケール。
    Locales,
    /// 機能が登録した供給元（[`crate::settings::source::SettingsSourceProvider`]）から取る。
    ///
    /// 候補や既定値が Host の公開情報など実行時の状態に依存する設定は、
    /// その機能が供給者として登録する。定義データは供給元の型を知らない。
    Provided,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingControl {
    Choice(OptionSource),
    /// 単一行のテキスト入力。候補を持たない値（path や URL）に使う。
    Text,
}

/// 1つの設定項目の定義。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingDefinition {
    pub key: SettingKey,
    /// 項目を表示するページID。
    pub page: &'static str,
    /// 表示名の翻訳キー。
    pub label: &'static str,
    /// 補足説明の翻訳キー。
    pub description: Option<&'static str>,
    pub control: SettingControl,
    pub value_kind: ValueKind,
    /// どのスコープまで保存を許すか。定義が無いスコープは保存できない。
    pub scopes: &'static [ScopeKind],
    /// どこにも保存されていないときの値。
    pub default: Option<SettingValue>,
}

impl SettingDefinition {
    pub fn accepts(&self, value: &SettingValue) -> bool {
        if value.kind() != self.value_kind {
            return false;
        }
        match &self.control {
            SettingControl::Choice(OptionSource::Values(options)) => {
                options.iter().any(|option| &option.value == value)
            }
            SettingControl::Choice(_) => true,
            SettingControl::Text => value.as_text().is_some_and(|text| !text.trim().is_empty()),
        }
    }

    pub fn allows_scope(&self, scope: &SettingsScope) -> bool {
        self.scopes.contains(&scope.kind())
    }
}

/// ナビゲーション最上位の分類。子を持つだけで、自分自身は設定を持たない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingCategory {
    pub id: &'static str,
    pub label: &'static str,
    pub groups: &'static [SettingGroup],
}

/// 分類の下に置く中間層。これも分類専用で、設定を持たない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingGroup {
    pub id: &'static str,
    pub label: &'static str,
    pub pages: &'static [&'static str],
}

/// ページを表示できる条件。UI はこの宣言だけを評価する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageAvailability {
    /// 常に表示する。
    Always,
    /// 指定した機能の View が稼働している間は表示しない。組み込みの代替ページがある場合に使う。
    UnlessFeatureViewActive {
        owner: &'static str,
        content_type: &'static str,
    },
    /// 指定した供給元が実行時に利用できるときだけ表示する。
    Provided { provider: PageProvider },
}

/// ページの表示条件が参照する供給元。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PageProvider {
    WebAccess,
    WebControl,
    ExtensionSettings,
}

impl PageProvider {
    /// 宣言と評価器が扱う全供給元。追加時は評価器の網羅 match も更新する。
    pub const ALL: &'static [PageProvider] =
        &[Self::WebAccess, Self::WebControl, Self::ExtensionSettings];
}

/// ページを開いたときの動作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageAction {
    /// Web 接続情報を取り直す。
    RefreshWeb,
}

/// 機能が所有するページ本文の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeaturePage {
    /// 現在の Web 接続情報。
    WebConnection,
    /// Web の招待と端末管理。
    WebDevices,
    /// 拡張が提供する設定。
    Extensions,
}

/// ページの表示条件が参照してよい機能 ID。
pub const PAGE_FEATURE_TERMINAL: &str = "snowfairy.terminal";
/// ページの表示条件が参照してよい View の content type。
pub const PAGE_VIEW_TERMINAL_GRID: &str = "snowfairy.content.terminal-grid.v1";

const KNOWN_PAGE_FEATURES: &[&str] = &[PAGE_FEATURE_TERMINAL];
const KNOWN_PAGE_VIEWS: &[&str] = &[PAGE_VIEW_TERMINAL_GRID];

/// 実際に設定項目を並べるページ。1ページに1つ以上の項目を持つ。
///
/// 例外として、保存値を持たない接続情報のようなページは
/// [`SettingPageContent::Feature`] とし、項目を持たない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingPage {
    pub id: &'static str,
    /// 分類ツリーに属するページだけ分類と中間層を持つ。持たないページはナビ末尾へ宣言順で並ぶ。
    pub category: Option<&'static str>,
    pub group: Option<&'static str>,
    pub label: &'static str,
    pub description: Option<&'static str>,
    pub content: SettingPageContent,
    pub availability: PageAvailability,
    pub on_open: Option<PageAction>,
}

/// ページ本文の供給元。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingPageContent {
    /// 定義データの設定項目から組み立てる。
    Settings,
    /// 機能が所有する実行時の状態を表示する。保存値を持たない。
    Feature(FeaturePage),
}

/// 定義データ一式。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionCatalog {
    categories: Vec<SettingCategory>,
    pages: Vec<SettingPage>,
    settings: Vec<SettingDefinition>,
}

impl DefinitionCatalog {
    pub fn new(
        categories: Vec<SettingCategory>,
        pages: Vec<SettingPage>,
        settings: Vec<SettingDefinition>,
    ) -> Self {
        Self {
            categories,
            pages,
            settings,
        }
    }

    pub fn categories(&self) -> &[SettingCategory] {
        &self.categories
    }

    pub fn pages(&self) -> &[SettingPage] {
        &self.pages
    }

    /// 分類ツリーを持たず、ナビ末尾へ宣言順で並ぶページ。
    pub fn appended_pages(&self) -> impl Iterator<Item = &SettingPage> {
        self.pages.iter().filter(|page| page.category.is_none())
    }

    pub fn settings(&self) -> &[SettingDefinition] {
        &self.settings
    }

    pub fn page(&self, id: &str) -> Option<&SettingPage> {
        self.pages.iter().find(|page| page.id == id)
    }

    pub fn definition(&self, key: SettingKey) -> Option<&SettingDefinition> {
        self.settings
            .iter()
            .find(|definition| definition.key == key)
    }

    /// ページに並べる項目を定義順で返す。
    pub fn settings_of(&self, page: &str) -> impl Iterator<Item = &SettingDefinition> {
        self.settings
            .iter()
            .filter(move |definition| definition.page == page)
    }

    pub fn first_page(&self) -> Option<&SettingPage> {
        self.categories
            .iter()
            .flat_map(|category| category.groups.iter())
            .find_map(|group| group.pages.first())
            .and_then(|page| self.page(page))
    }

    /// ナビゲーションが壊れていないかを検証する。
    pub fn validate(&self) -> Result<(), String> {
        for category in &self.categories {
            if self
                .categories
                .iter()
                .filter(|other| other.id == category.id)
                .count()
                > 1
            {
                return Err(format!("分類IDが重複しています: {}", category.id));
            }
            if category.groups.is_empty() {
                return Err(format!("分類にページがありません: {}", category.id));
            }
        }
        for group in self.categories.iter().flat_map(|c| c.groups.iter()) {
            if group.pages.is_empty() {
                return Err(format!("中間層にページがありません: {}", group.id));
            }
        }
        for page in &self.pages {
            if self.pages.iter().filter(|p| p.id == page.id).count() > 1 {
                return Err(format!("ページIDが重複しています: {}", page.id));
            }
            match (page.category, page.group) {
                (Some(category_id), Some(group_id)) => {
                    let owned = self.categories.iter().any(|category| {
                        category.id == category_id
                            && category
                                .groups
                                .iter()
                                .any(|group| group.id == group_id && group.pages.contains(&page.id))
                    });
                    if !owned {
                        return Err(format!("ページが分類ツリーに属していません: {}", page.id));
                    }
                }
                (None, None) => {
                    if self.categories.iter().any(|category| {
                        category
                            .groups
                            .iter()
                            .any(|group| group.pages.contains(&page.id))
                    }) {
                        return Err(format!(
                            "分類を持たないページが分類ツリーに含まれています: {}",
                            page.id
                        ));
                    }
                }
                _ => {
                    return Err(format!("ページの分類と中間層が揃っていません: {}", page.id));
                }
            }
            match page.availability {
                PageAvailability::Always => {}
                PageAvailability::UnlessFeatureViewActive {
                    owner,
                    content_type,
                } => {
                    if !KNOWN_PAGE_FEATURES.contains(&owner) {
                        return Err(format!(
                            "未知の機能を参照しています: {} -> {}",
                            page.id, owner
                        ));
                    }
                    if !KNOWN_PAGE_VIEWS.contains(&content_type) {
                        return Err(format!(
                            "未知の View を参照しています: {} -> {}",
                            page.id, content_type
                        ));
                    }
                }
                PageAvailability::Provided { .. } => {} // 型で網羅されている。
            }
            // 機能が所有するページは保存値を持たないため、項目を要求しない。
            if page.content == SettingPageContent::Settings
                && self.settings_of(page.id).next().is_none()
            {
                return Err(format!("ページに設定項目がありません: {}", page.id));
            }
        }
        for definition in &self.settings {
            if self
                .settings
                .iter()
                .filter(|other| other.key == definition.key)
                .count()
                > 1
            {
                return Err(format!(
                    "設定キーが重複しています: {}",
                    definition.key.as_str()
                ));
            }
            if self.page(definition.page).is_none() {
                return Err(format!(
                    "設定のページが存在しません: {} -> {}",
                    definition.key.as_str(),
                    definition.page
                ));
            }
            if definition.scopes.is_empty() {
                return Err(format!(
                    "設定にスコープがありません: {}",
                    definition.key.as_str()
                ));
            }
            if let Some(default) = &definition.default
                && !definition.accepts(default)
            {
                return Err(format!(
                    "既定値が定義と一致しません: {}",
                    definition.key.as_str()
                ));
            }
        }
        Ok(())
    }
}

/// 表示ラベルの翻訳キーを取り出す。
pub fn label_key(label: Label) -> Option<&'static str> {
    match label {
        Label::Key(key) => Some(key),
        Label::Literal(_) => None,
    }
}
