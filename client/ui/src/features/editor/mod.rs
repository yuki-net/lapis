use crate::timer::Timer;
use std::{collections::HashMap, ops::Range, time::Duration};

use gpui::{
    App, Bounds, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Render, ShapedLine,
    SharedString, Style, TextRun, UTF16Selection, Window, div, fill, point, prelude::*, px, size,
};

use crate::{
    app::*,
    client_adapter::{ClientSnapshot, ClientWorker, DocumentClient},
    components::{ScrollAxis, ScrollState, scroll_viewport},
    features::id,
};
use types::document::{Document, DocumentConnection, DocumentError};
use types::editor_core::DocumentId;
use ui_kit::theme;
mod actions;
mod canvas;
mod input;
mod interactions;
mod syntax;
mod widths;
use canvas::{EditorElement, EditorLineLayout};

pub(super) fn descriptor() -> types::extension_ui::FeatureDescriptor {
    use types::extension_ui::UiContribution;

    types::extension_ui::FeatureDescriptor::core(id::FEATURE_EDITOR)
        .contributes(UiContribution::command(
            id::COMMAND_NEW_DOCUMENT,
            "command.new-document",
            "document-new",
            10,
        ))
        .contributes(UiContribution::command(
            id::COMMAND_OPEN_DOCUMENT,
            "command.open-document",
            "folder-open",
            19,
        ))
        .contributes(UiContribution::command(
            id::COMMAND_OPEN_WORKSPACE,
            "command.open-workspace",
            "folder-open",
            20,
        ))
        .contributes(UiContribution::command(
            id::COMMAND_SAVE_DOCUMENT,
            "command.save-document",
            "document-save",
            30,
        ))
        .contributes(UiContribution::command(
            id::COMMAND_TOGGLE_PREVIEW,
            "command.toggle-preview",
            "preview",
            40,
        ))
}

pub(super) fn rust_descriptor() -> types::extension_ui::FeatureDescriptor {
    types::extension_ui::FeatureDescriptor::bundled(
        id::FEATURE_RUST,
        [types::extension_ui::ActivationCondition::OnLanguage(
            "rust".into(),
        )],
    )
    .requires("workspace.process")
}

pub(crate) enum EditorEvent {
    Snapshot(Box<ClientSnapshot>),
    Idle,
    Status(String),
    WorkspaceSearch(String),
}

pub(crate) struct Editor {
    syntax_worker: ClientWorker<syntax::SyntaxCache>,
    syntax_generation: std::sync::Arc<std::sync::atomic::AtomicU64>,
    syntax_busy: bool,
    syntax_lines: Option<syntax::Lines>,
    line_widths: widths::LineWidths,
    session: Document,
    document_id: Option<DocumentId>,
    worker: ClientWorker<DocumentClient>,
    generation: u64,
    snapshot_sequence: u64,
    pub(crate) host: u64,
    pub(crate) excluded_documents: Vec<DocumentId>,
    pub(crate) only_documents: Option<Vec<DocumentId>>,
    recovery: bool,
    recovering: bool,
    enabled: bool,
    edit_epoch: Option<crate::client_adapter::EditEpoch>,
    in_flight: usize,
    group_sync_pending: bool,
    /// 入力中で反映できなかった共有の active 文書。次の snapshot 受理で反映する。
    /// snapshot 全体ではなく選択だけを持つことで、より新しい snapshot に追い越されない。
    shared_active: DeferredSharedActive,
    sync_pending: bool,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    status: String,
    owner: Option<types::editor_core::SessionId>,
    is_owner: bool,
    focus_handle: FocusHandle,
    is_selecting: bool,
    last_editor_bounds: Option<Bounds<Pixels>>,
    last_line_layouts: Vec<EditorLineLayout>,
    editor_scroll: ScrollState,
    search_matches: Vec<Range<usize>>,
    views: HashMap<DocumentId, (Range<usize>, bool)>,
    scroll_positions: HashMap<DocumentId, gpui::Point<gpui::Pixels>>,
}

impl gpui::EventEmitter<EditorEvent> for Editor {}

/// 入力中に保留した共有の active。
///
/// snapshot 全体を保留すると、入力完了時に届くより新しい snapshot に追い越されて
/// `accept_snapshot` の sequence 検査で拒否され、共有の active が失われる。
/// 選択だけを保留し、次に受理する snapshot の active を差し替える。
#[derive(Default)]
struct DeferredSharedActive(Option<DocumentId>);

impl DeferredSharedActive {
    /// 共有の active を保留する。入力中は本文も選択も変えない。
    fn defer(&mut self, id: Option<DocumentId>) {
        self.0 = id;
    }

    /// ユーザーが明示的に選んだので保留を捨てる。
    ///
    /// 後からの明示的なタブ選択は共有より優先する。捨てないと、その選択を
    /// 反映した snapshot を受理するときに保留中の active が上書きしてしまう。
    fn explicit_selection(&mut self) {
        self.0 = None;
    }

    /// 受理する snapshot の active に保留を反映する。共有側で閉じられた文書は選ばない。
    fn apply_to(&mut self, active: &mut Option<DocumentId>, tabs: &[client_state::DocumentTab]) {
        let Some(id) = self.0.take() else {
            return;
        };
        if tabs.iter().any(|tab| tab.id == id) {
            *active = Some(id);
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.syntax_generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

mod editing;
mod lifecycle;
mod render;
mod state;
mod sync;
#[cfg(test)]
mod tests;
