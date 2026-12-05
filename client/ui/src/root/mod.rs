use crate::{
    app::{ConnectionIdentity, DesktopServices, InitialView},
    client_adapter::{ClientWorker, DocumentClient},
    commands::UiCommand,
    features::{
        self,
        command_search::{DoubleShiftDetector, QuickSearch, QuickSearchEvent},
        conversation::ConversationFeature,
        editor::{Editor, EditorEvent},
        files::FilesFeature,
        id,
        preview::PreviewFeature,
        resource_manager::{ProcessWorker, ResourceManagerFeature},
        search::SearchFeature,
        settings::SettingsFeature,
        settings_sources::SettingsSources,
        terminal::TerminalContext,
        update::UpdateFeature,
    },
    shell::main::Shell,
    composition::ClientExtension,
    workbench::{ViewScope, WorkbenchState},
};
use client_state::EditorSession;
use gpui::{
    AnyView, AppContext, Context, Entity, Focusable, Render, Subscription, Window, div, prelude::*,
};
use protocol_types::extension_ui::{ViewId, ZonePosition};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

mod background;
mod command;
mod conversation;
mod extensions;
mod session_view;
mod snapshot;
#[cfg(test)]
mod tests;
mod workbench;

mod desktop_root;
mod subscriptions;
static NEXT_THEME_SOURCE: AtomicU64 = AtomicU64::new(1);

/// 有効設定ではなく、現在実行中で有効な表示宣言があるかを使う。
fn extension_view_available(
    snapshot: Option<&client_state::ExtensionContributionSnapshot>,
    owner: &str,
    content_type: &str,
) -> bool {
    snapshot.is_some_and(|snapshot| snapshot.has_active_view(owner, content_type))
}

/// 切断中や起動中は直前の表示状態を維持し、確定した目録だけで切り替える。
fn extension_view_hidden(
    snapshot: Option<&client_state::ExtensionContributionSnapshot>,
    owner: &str,
    content_type: &str,
) -> Option<bool> {
    let snapshot = snapshot?;
    if snapshot
        .extensions()
        .iter()
        .find(|entry| entry.id == owner)
        .is_some_and(|entry| entry.active.is_none())
    {
        return None;
    }
    Some(!snapshot.has_active_view(owner, content_type))
}

fn contributed_zone(zone: protocol_types::extension_ui::ContributedZone) -> ZonePosition {
    match zone {
        protocol_types::extension_ui::ContributedZone::Main => ZonePosition::Main,
        protocol_types::extension_ui::ContributedZone::Left => ZonePosition::Left,
        protocol_types::extension_ui::ContributedZone::Bottom => ZonePosition::Bottom,
        protocol_types::extension_ui::ContributedZone::Right => ZonePosition::Right,
    }
}

enum PathRequest {
    Open(std::path::PathBuf),
    Save(std::path::PathBuf, protocol_types::editor_core::DocumentId),
    CloseSave(std::sync::mpsc::Sender<Result<String, String>>),
}

type PersistSignature = (
    Vec<(
        protocol_types::editor_core::DocumentId,
        protocol_types::document::Revision,
        bool,
    )>,
    Option<(
        protocol_types::editor_core::DocumentId,
        std::ops::Range<usize>,
        usize,
        f32,
        f32,
    )>,
    client_state::ConversationViewState,
    Option<protocol_types::editor_core::ConversationId>,
    Option<Vec<client_terminal_state::RestoredTerminal>>,
    protocol_types::extension_ui::ChromeLayout,
);

pub(crate) struct DesktopRoot {
    pub(crate) shell: Entity<Shell>,
    pub(crate) group: Entity<crate::window_host::WindowGroup>,
    /// Terminal のタブ個体と Session を所有する機能。Composition Root だけが具体型を知る。
    terminal: std::rc::Rc<std::cell::RefCell<features::terminal::TerminalLifecycle>>,
    terminal_view: ViewId,
    pub(crate) editor: Entity<Editor>,
    files: Entity<FilesFeature>,
    /// Composition Root が組み立てた外部拡張。本体は具体型を知らない。
    extensions: Vec<Box<dyn ClientExtension>>,
    resources: Entity<ResourceManagerFeature>,
    search: Entity<SearchFeature>,
    conversation: Entity<ConversationFeature>,
    preview: Entity<PreviewFeature>,
    preview_revision: Option<(
        protocol_types::editor_core::DocumentId,
        protocol_types::document::Revision,
    )>,
    line_ending_cache: Option<(
        (
            protocol_types::editor_core::DocumentId,
            protocol_types::document::Revision,
        ),
        &'static str,
    )>,
    settings: Entity<SettingsFeature>,
    /// 更新の通知・同意画面。install layout を検出できない実行では持たない。
    update: Option<Entity<UpdateFeature>>,
    quick_search: Entity<QuickSearch>,
    universal_search: Entity<QuickSearch>,
    locale_packs: Vec<protocol_types::localization::LocalePack>,
    universal_search_open: bool,
    universal_previous_focus: Option<gpui::FocusHandle>,
    path_request: Option<PathRequest>,
    extension_input: Option<crate::composition::ExtensionInput>,
    _subscriptions: Vec<Subscription>,
    double_shift: DoubleShiftDetector,
    pub(crate) worker: ClientWorker<DocumentClient>,
    factory: crate::app::WindowFactory,
    persist_task: Option<gpui::Task<()>>,
    persist_signature: Option<PersistSignature>,
    /// 保存済み Resource を読み戻せなかった理由。同じ破損を毎回通知しないために保持する。
    persist_resource_error: std::cell::Cell<Option<String>>,
    workbench_publish_signature: Option<client_state::ConversationViewState>,
    /// Workspace view の購読から受け取った共有 view を UI へ反映する。
    /// 適用中に次の通知が来ても取りこぼさないよう、完了後にもう一度確認する。
    session_view: Option<crate::app::SessionViewHandle>,
    session_view_applying: bool,
    /// 反映中に見送った view 通知があるか。完了時に再確認する。
    /// 見送った時だけ立て、変化が無いのに再投入しない。
    session_view_pending: bool,
    session_view_task: Option<gpui::Task<()>>,
    /// 接続中の Workspace の共有状態が古い可能性があるか。表示に出す。
    session_view_stale: bool,
    /// Editor の処理中に見送った snapshot 再取得。Idle で実行する。
    session_view_resync_pending: bool,
    #[cfg(not(target_family = "wasm"))]
    native_smoke_requested: bool,
    workbench_watch: Option<client_state::WorkbenchWatch>,
    workbench_revision: u64,
    workbench: WorkbenchState,
    connection: Option<ConnectionIdentity>,
    window_title: Option<String>,
    /// 直近の公開宣言とバー配置。取得・保存は background で行う。
    declaration_cache: Option<client_state::DeclarationCache>,
    /// キャッシュからバー配置を読み終えるまで、既定値での上書き保存を止める。
    chrome_layout_restored: bool,
}

struct TerminalContextTarget<'a> {
    conversation: protocol_types::editor_core::ConversationId,
    record: Option<&'a client_state::ConversationRecord>,
}

/// Resource固定のタブはそのResourceを所有する会話を使う。未確定なら既存コンテキストへ
/// フォールバックしない。
fn terminal_context_target<'a>(
    scope: Option<&ViewScope>,
    current: &protocol_types::editor_core::ConversationId,
    records: &'a [client_state::ConversationRecord],
) -> Option<TerminalContextTarget<'a>> {
    if let Some(ViewScope::Resource(resource)) = scope {
        return records
            .iter()
            .find(|record| {
                record.terminals.iter().any(|terminal| {
                    terminal
                        .id
                        .as_ref()
                        .is_some_and(|id| id.as_str() == resource)
                })
            })
            .map(|record| TerminalContextTarget {
                conversation: record.id.clone(),
                record: Some(record),
            });
    }
    let record = records.iter().find(|record| &record.id == current);
    // 現在の会話が一時的に見つからない間は保持する。
    record.map(|record| TerminalContextTarget {
        conversation: record.id.clone(),
        record: Some(record),
    })
}

/// 共有状態として通知するWorkbench部分だけを取り出す。Cursorやdraftは保存経路に任せる。
fn workbench_publish_view(
    layout: &client_state::ConversationViewState,
) -> client_state::ConversationViewState {
    layout.clone().for_shared_workbench()
}
