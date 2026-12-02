use std::path::PathBuf;
use types::editor_core::DocumentId;
use types::extension_ui::ViewId;

use crate::workbench::{ViewInstanceKey, ViewScope};

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = lapis, no_json)]
pub struct InvokeCommand(pub String);

pub const EXTRA_COMMANDS: &[&str] = &[
    crate::ids::COMMAND_OPEN_WORKSPACE,
    crate::ids::COMMAND_TOGGLE_PANEL_CONTROLS,
    crate::ids::COMMAND_BIND_VIEW_SHARED,
    #[cfg(debug_assertions)]
    crate::ids::COMMAND_TOGGLE_DEVTOOL,
];

#[derive(Clone)]
pub enum UiCommand {
    NewDocument,
    OpenFile,
    OpenWorkspace,
    OpenRecent(PathBuf),
    OpenPath(PathBuf),
    Save,
    SaveAs,
    CloseWorkspace,
    NewFolder,
    CloneRepository,
    NewWindow,
    ConnectHost,
    SwitchWorkspace(String),
    CloseWindow,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    MoveTab(crate::DraggedPanelTab, crate::PanelId),
    ReleaseTab(crate::DraggedPanelTab, crate::ScreenPoint),
    Undo,
    Redo,
    Find,
    FindNext,
    FindWorkspace,
    Quit,
    Cut,
    Copy,
    Paste,
    ActivateDocument(DocumentId),
    /// 外部 Resource を参照するタブを操作対象にする。Resource の意味は View が決める。
    ActivateViewResource {
        view: ViewId,
        resource: String,
    },
    CloseDocument(DocumentId),
    CloseTabs(Vec<crate::PanelTab>),
    SelectConversation(types::editor_core::ConversationId),
    SetViewBinding {
        view: ViewInstanceKey,
        scope: ViewScope,
    },
    AcceptRemoteWorkbench,
    RetryLocalWorkbench,
    QuickSearch,
}
