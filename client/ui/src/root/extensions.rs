//! 外部拡張から本体への要求の受け口。
//!
//! 拡張は Worktree の操作対象切替と追加入力だけを要求できる。何を保存し、どの
//! 会話を対象にするかは本体が決める。

use super::*;
use crate::composition::{ExtensionActions, ExtensionInput};
use gpui::{App, WeakEntity, Window};
use protocol_types::editor_core::{TaskId, WorkspaceId};

pub(super) struct RootActions {
    root: WeakEntity<DesktopRoot>,
}

impl RootActions {
    pub(super) fn new(root: WeakEntity<DesktopRoot>) -> Self {
        Self { root }
    }
}

impl ExtensionActions for RootActions {
    fn open_worktree(
        &self,
        workspace: &WorkspaceId,
        worktree: Option<&TaskId>,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let workspace = workspace.clone();
        let worktree = worktree.cloned();
        let _ = self.root.update(cx, |root, cx| {
            let view = root.persisted_view(cx);
            root.editor.update(cx, |editor, cx| {
                editor.submit(
                    false,
                    move |client| {
                        if client.editor.workspace_id() != Some(&workspace) {
                            return Err("会話の操作対象が変わっています。選び直してください".into());
                        }
                        client.persist_view(view)?;
                        client
                            .conversation
                            .set_worktree(
                                &mut client.editor,
                                client.git.as_deref(),
                                worktree.as_ref(),
                            )
                            .map_err(|error| error.to_string())
                    },
                    cx,
                )
            });
        });
    }

    fn discard_worktree(
        &self,
        workspace: &WorkspaceId,
        worktree: &TaskId,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let workspace = workspace.clone();
        let worktree = worktree.clone();
        let _ = self.root.update(cx, |root, cx| {
            let view = root.persisted_view(cx);
            root.editor.update(cx, |editor, cx| {
                editor.submit(
                    false,
                    move |client| {
                        if client.editor.workspace_id() != Some(&workspace) {
                            return Err("Worktreeの操作対象が変わっています".into());
                        }
                        client.persist_view(view)?;
                        client
                            .conversation
                            .discard_worktree(&mut client.editor, client.git.as_deref(), &worktree)
                            .map_err(|error| error.to_string())
                    },
                    cx,
                )
            });
        });
    }

    fn request_input(&self, input: ExtensionInput, window: &mut Window, cx: &mut App) {
        let _ = self.root.update(cx, |root, cx| {
            let title = input.title().to_owned();
            root.extension_input = Some(input);
            root.quick_search
                .update(cx, |search, cx| search.open_input(&title, "", cx));
            root.shell.update(cx, |shell, cx| {
                shell.open_view_in_zone(ZonePosition::Right, id::VIEW_COMMAND_SEARCH.into(), cx)
            });
            crate::gpui_compat::focus(window, &root.quick_search.read(cx).focus_handle(), cx);
        });
    }
}
