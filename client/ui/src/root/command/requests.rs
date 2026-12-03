use super::super::*;
use crate::features::id;
use gpui::Window;
use protocol_types::extension_ui::ZonePosition;

impl DesktopRoot {
    /// Updates the root shell's status and publishes it to the window group.
    pub(crate) fn set_status(&mut self, status: String, cx: &mut Context<Self>) {
        self.group.update(cx, |group, cx| {
            group.status = status.clone();
            cx.notify();
        });
        self.shell
            .update(cx, |shell, cx| shell.set_status(status, cx));
    }

    pub(in crate::root) fn submit_path(&mut self, input: String, cx: &mut Context<Self>) {
        let Some(request) = self.path_request.take() else {
            return;
        };
        let (root, document) = match request {
            PathRequest::Open(root) => (root, None),
            PathRequest::Save(root, document) => (root, Some(document)),
            PathRequest::CloseSave(sender) => {
                let _ = sender.send(Ok(input));
                return;
            }
        };
        self.editor.update(cx, |editor, cx| {
            editor.submit(
                false,
                move |client| {
                    let target = client
                        .editor
                        .workspace_path(&root, &input)
                        .map_err(|error| error.to_string())?;
                    if let Some(document) = document {
                        if client.editor.active_document_id() != Some(&document) {
                            return Err(
                                "保存対象が切り替わりました。保存をやり直してください".to_owned()
                            );
                        }
                        client
                            .editor
                            .save_document_to(target)
                            .map_err(|error| error.to_string())?;
                        Ok(())
                    } else {
                        client
                            .editor
                            .open_path(target)
                            .map_err(|error| error.to_string())
                    }
                },
                cx,
            );
        });
    }

    pub(crate) fn remote_path_scope(&self, cx: &gpui::App) -> Option<std::path::PathBuf> {
        self.factory
            .path_scope()
            .map(|initial| self.shell.read(cx).session.root.clone().unwrap_or(initial))
    }

    pub(in crate::root) fn close_universal_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.universal_search_open {
            self.universal_search_open = false;
            if let Some(focus) = self.universal_previous_focus.take() {
                crate::gpui_compat::focus(window, &focus, cx);
            }
            cx.notify();
        }
    }

    pub(in crate::root) fn show_path_request(
        &mut self,
        request: PathRequest,
        title: &'static str,
        suggested: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.path_request = Some(request);
        self.quick_search
            .update(cx, |search, cx| search.open_path(title, suggested, cx));
        self.shell.update(cx, |shell, cx| {
            shell.open_view_in_zone(ZonePosition::Right, id::VIEW_COMMAND_SEARCH.into(), cx)
        });
        crate::gpui_compat::focus(window, &self.quick_search.read(cx).focus_handle(), cx);
    }

    pub(crate) fn request_close_path(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> std::sync::mpsc::Receiver<Result<String, String>> {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.show_path_request(
            PathRequest::CloseSave(sender),
            "Hostに保存して閉じる",
            "new-file.txt",
            window,
            cx,
        );
        receiver
    }
}
