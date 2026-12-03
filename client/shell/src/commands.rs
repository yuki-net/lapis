use protocol_types::editor_core::DocumentId;
use protocol_types::extension_ui::ViewId;
use std::path::PathBuf;

use crate::workbench::{ViewInstanceKey, ViewScope};

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = snowfairy, no_json)]
pub struct InvokeCommand(pub String);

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
    SelectConversation(protocol_types::editor_core::ConversationId),
    SetViewBinding {
        view: ViewInstanceKey,
        scope: ViewScope,
    },
    AcceptRemoteWorkbench,
    RetryLocalWorkbench,
    QuickSearch,
}
