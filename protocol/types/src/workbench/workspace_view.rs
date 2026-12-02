use crate::editor_core::{DocumentId, WorkspaceId};
use crate::workspace::WorkspaceRelativePath;
use serde::{Deserialize, Serialize};

use super::layout::ZoneLayoutViewState;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConversationViewState {
    #[serde(default)]
    pub layout: Option<ZoneLayoutViewState>,
    #[serde(default = "default_show_panel_controls")]
    pub show_panel_controls: bool,
    #[serde(default)]
    pub workbench: WorkbenchViewState,
    /// Workspaceに属する文書と表示位置。端末側の絶対pathは含めない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<SharedWorkspaceView>,
    /// パネル外バーの利用者配置。端末ローカルで、共有 Workbench には送らない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome: Option<crate::extension_ui::ChromeLayout>,
}

fn default_show_panel_controls() -> bool {
    true
}

impl Default for ConversationViewState {
    fn default() -> Self {
        Self {
            layout: None,
            show_panel_controls: true,
            workbench: WorkbenchViewState::default(),
            workspace: None,
            chrome: None,
        }
    }
}

impl ConversationViewState {
    /// 旧 Client が省略した View ID を、同じ用途の以前の Layout から補う。
    pub fn preserve_view_ids_from(&mut self, previous: &Self) {
        fn preserve(
            next: &mut Option<ZoneLayoutViewState>,
            previous: &Option<ZoneLayoutViewState>,
        ) {
            if let (Some(next), Some(previous)) = (next, previous) {
                next.preserve_view_ids_from(previous);
            }
        }
        preserve(&mut self.layout, &previous.layout);
    }

    /// 共有Workbenchへ通知できる状態に整える。
    /// 配置とタブ一覧は共有し、Workspaceの表示位置とアクティブタブはClient固有に残す。
    pub fn for_shared_workbench(mut self) -> Self {
        self.workspace = None;
        // バー配置は端末ローカル。共有先の Client に別端末の表示を押し付けない。
        self.chrome = None;
        if let Some(layout) = &mut self.layout {
            layout.clear_active_tabs();
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedWorkspaceView {
    pub workspace_id: WorkspaceId,
    pub open_documents: Vec<SharedDocumentView>,
    pub active_path: Option<WorkspaceRelativePath>,
    pub active_document_id: Option<DocumentId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedDocumentView {
    pub document_id: Option<DocumentId>,
    pub path: Option<WorkspaceRelativePath>,
    pub cursor_char: u64,
    pub selection_start: u64,
    pub selection_end: u64,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub draft_content: Option<String>,
}

/// 同じ Workspace を開いている Client 間で共有する画面状態。
/// Client 固有の絶対 path と未保存内容は含めない。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceView {
    pub open_documents: Vec<WorkspaceDocumentView>,
    pub active_path: Option<WorkspaceRelativePath>,
    pub active_document_id: Option<DocumentId>,
}

/// 共有する文書の表示位置。未保存内容は運ばない。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceDocumentView {
    pub document_id: Option<DocumentId>,
    pub path: Option<WorkspaceRelativePath>,
    pub cursor_char: u64,
    pub selection_start: u64,
    pub selection_end: u64,
    pub scroll_x: f32,
    pub scroll_y: f32,
}

impl WorkspaceView {
    /// Workbench 共有用の view から、未保存内容を落とした session 共有用の値を作る。
    pub fn from_shared(shared: &SharedWorkspaceView) -> Self {
        Self {
            open_documents: shared
                .open_documents
                .iter()
                .map(|document| WorkspaceDocumentView {
                    document_id: document.document_id.clone(),
                    path: document.path.clone(),
                    cursor_char: document.cursor_char,
                    selection_start: document.selection_start,
                    selection_end: document.selection_end,
                    scroll_x: document.scroll_x,
                    scroll_y: document.scroll_y,
                })
                .collect(),
            active_path: shared.active_path.clone(),
            active_document_id: shared.active_document_id.clone(),
        }
    }
}

/// Viewの表示上の所属。Host上の実行資源は含めない。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchViewState {
    pub bindings: Vec<ViewBindingState>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewBindingState {
    pub view: String,
    pub scope: ViewScopeState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewScopeState {
    SharedWorkbench,
    Resource(String),
}
