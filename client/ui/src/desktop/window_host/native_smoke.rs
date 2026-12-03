//! 隔離したWorkspaceでNative Windowの寿命・所属・共有状態を検証する。
use super::*;

struct SmokeFailConversation;

type SmokeSavedConversation = Option<client_state::ConversationState>;

struct SmokeRecordingConversation {
    inner: std::sync::Arc<dyn client_state::ConversationRepository>,
    saved: std::sync::Arc<std::sync::Mutex<SmokeSavedConversation>>,
}

impl client_state::ConversationRepository for SmokeRecordingConversation {
    fn load(
        &self,
    ) -> Result<client_state::ConversationState, protocol_types::workspace::WorkspaceError> {
        self.inner.load()
    }

    fn save(
        &self,
        expected: &client_state::ConversationState,
        projects: &[client_state::Project],
        records: &[client_state::ConversationRecord],
        active: &protocol_types::editor_core::ConversationId,
    ) -> Result<(), protocol_types::workspace::WorkspaceError> {
        self.inner.save(expected, projects, records, active)?;
        *self.saved.lock().unwrap() =
            Some((projects.to_vec(), records.to_vec(), Some(active.clone())));
        Ok(())
    }
}

impl client_state::ConversationRepository for SmokeFailConversation {
    fn load(
        &self,
    ) -> Result<client_state::ConversationState, protocol_types::workspace::WorkspaceError> {
        Ok(Default::default())
    }

    fn save(
        &self,
        _: &client_state::ConversationState,
        _: &[client_state::Project],
        _: &[client_state::ConversationRecord],
        _: &protocol_types::editor_core::ConversationId,
    ) -> Result<(), protocol_types::workspace::WorkspaceError> {
        Err(protocol_types::workspace::WorkspaceError::new(
            "smoke view persistence failure",
        ))
    }
}

pub(crate) fn run_native_smoke(
    root: &mut DesktopRoot,
    window: &mut Window,
    cx: &mut Context<DesktopRoot>,
) {
    let id = root.editor.read(cx).document_id().unwrap();
    let shared_path = root.editor.read(cx).document().path().unwrap().to_owned();
    let shared_conversation = root
        .group
        .read(cx)
        .latest
        .as_ref()
        .unwrap()
        .conversation
        .clone();
    let expected_documents = root
        .group
        .read(cx)
        .latest
        .as_ref()
        .unwrap()
        .tabs
        .iter()
        .map(|tab| tab.id.clone())
        .collect::<Vec<_>>();
    let handle = window.window_handle();
    cx.spawn(async move |this, cx| {
        // 起動直後の描画とidleのCPUサンプルを分ける。
        crate::timer::Timer::after(std::time::Duration::from_millis(500)).await;
        #[cfg(debug_assertions)]
        if std::env::var_os("SNOWFAIRY_INSPECTOR_SMOKE").is_some() {
            crate::devtools::native_smoke::run(handle, cx).await;
        }
        verify_conversation_switch_routes(&this, handle, cx).await;
        verify_panel_layout_resize(&this, handle, cx).await;
        #[cfg(target_os = "windows")]
        verify_panel_drag_resize(&this, handle, cx).await;
        eprintln!("SMOKE baseline sample begin");
        crate::timer::Timer::after(std::time::Duration::from_secs(5)).await;
        // UI と同じ on_drag → Escape / Window 外 MouseUp を通す。
        #[cfg(target_os = "windows")]
        {
            let shell = this.update(cx, |root, _| root.shell.clone()).unwrap();
            simulate_tab_drag(&this, &shell, handle, true, None, cx).await;
            this.update(cx, |root, cx| {
                assert_eq!(root.group.read(cx).members.len(), 1);
                assert!(root.group.read(cx).documents(ROOT_HOST).contains(&id));
                eprintln!("SMOKE Escape keeps source tab OK");
            })
            .unwrap();
            simulate_tab_drag(&this, &shell, handle, false, None, cx).await;
        }
        #[cfg(not(target_os = "windows"))]
        this.update(cx, |root, cx| {
            root.detach_tab(0, PanelTab::Document(id.clone()), cx)
        })
        .unwrap();
        wait_for(&this, cx, None).await;
        #[cfg(debug_assertions)]
        if std::env::var_os("SNOWFAIRY_INSPECTOR_SMOKE").is_some() {
            let child = this
                .update(cx, |root, cx| {
                    root.group
                        .read(cx)
                        .members
                        .iter()
                        .find(|(host, _)| **host != ROOT_HOST)
                        .unwrap()
                        .1
                        .handle
                })
                .unwrap();
            crate::devtools::native_smoke::check_pair(handle, child, cx).await;
        }
        this.update(cx, |root, cx| {
            assert_eq!(root.group.read(cx).members.len(), 2);
            eprintln!("SMOKE drag outside creates native window OK");
        })
        .unwrap();
        verify_conversation_switch_with_detached_window(&this, handle, cx).await;
        crate::timer::Timer::after(std::time::Duration::from_millis(500)).await;
        eprintln!("SMOKE idle sample begin");
        crate::timer::Timer::after(std::time::Duration::from_secs(5)).await;
        this.update(cx, |root, cx| {
            assert_eq!(root.group.read(cx).members.len(), 2);
            let child = *root
                .group
                .read(cx)
                .members
                .keys()
                .find(|id| **id != 0)
                .unwrap();
            assert_eq!(root.group.read(cx).documents(child), vec![id.clone()]);
            let child_editor = root.group.read(cx).members[&child].editor.clone();
            assert_eq!(child_editor.read(cx).document_id(), Some(id.clone()));
            assert_ne!(root.editor.read(cx).document_id(), Some(id.clone()));
            child_editor.update(cx, |editor, cx| editor.replace_selection("smoke edit ", cx));
            eprintln!("SMOKE ownership and independent active documents OK");
        })
        .unwrap();
        wait_for(&this, cx, None).await;
        this.update(cx, |root, cx| {
            let child = *root
                .group
                .read(cx)
                .members
                .keys()
                .find(|host| **host != ROOT_HOST)
                .unwrap();
            let worker = root.worker.clone();
            let _ = worker.request(|client| {
                client.edit_chain.restart();
                Ok(())
            });
            let editor = root.group.read(cx).members[&child].editor.clone();
            editor.update(cx, |editor, cx| {
                editor.replace_selection("view-only recovery ", cx);
            });
        })
        .unwrap();
        wait_for(&this, cx, None).await;
        let (child, child_handle) = this
            .update(cx, |root, cx| {
                let child = *root
                    .group
                    .read(cx)
                    .members
                    .keys()
                    .find(|host| **host != ROOT_HOST)
                    .unwrap();
                let editor = root.group.read(cx).members[&child].editor.clone();
                assert!(editor.read(cx).needs_recovery());
                assert!(
                    editor
                        .read(cx)
                        .document()
                        .content_for_save()
                        .contains("smoke edit")
                );
                assert!(
                    !root
                        .group
                        .read(cx)
                        .latest
                        .as_ref()
                        .unwrap()
                        .documents
                        .iter()
                        .find(|cache| cache.id == id)
                        .unwrap()
                        .document
                        .content_for_save()
                        .contains("view-only recovery")
                );
                (child, root.group.read(cx).members[&child].handle)
            })
            .unwrap();
        child_handle
            .update(cx, |_, window, cx| {
                this.update(cx, |root, cx| {
                    root.group.update(cx, |group, cx| {
                        group.synchronization_required = true;
                        cx.notify();
                    });
                    root.close_hosts(child, None, window, cx);
                })
            })
            .unwrap()
            .unwrap();
        wait_for(&this, cx, None).await;
        this.update(cx, |root, cx| {
            let group = root.group.read(cx);
            assert!(!group.closing);
            assert!(!group.synchronization_required);
            assert!(group.documents(child).contains(&id));
            assert!(group.members[&child].editor.read(cx).needs_recovery());
            eprintln!("SMOKE Close retry preserves view-only recovery draft OK");
        })
        .unwrap();
        handle
            .update(cx, |_, window, cx| {
                this.update(cx, |root, cx| {
                    root.group.update(cx, |group, cx| {
                        group.synchronization_required = true;
                        cx.notify();
                    });
                    root.close_application(window, cx);
                })
            })
            .unwrap()
            .unwrap();
        wait_for(&this, cx, None).await;
        this.update(cx, |root, cx| {
            let group = root.group.read(cx);
            assert!(!group.closing);
            assert!(!group.synchronization_required);
            assert!(group.documents(child).contains(&id));
            assert!(group.members[&child].editor.read(cx).needs_recovery());
            eprintln!("SMOKE Quit retry preserves view-only recovery draft OK");
        })
        .unwrap();
        this.update(cx, |root, cx| {
            let editor = root.group.read(cx).members[&child].editor.clone();
            editor.update(cx, |editor, cx| editor.recover_draft(cx));
        })
        .unwrap();
        wait_for(&this, cx, None).await;
        this.update(cx, |root, cx| {
            let child = *root
                .group
                .read(cx)
                .members
                .keys()
                .find(|host| **host != ROOT_HOST)
                .unwrap();
            let recovered = root
                .group
                .read(cx)
                .documents(child)
                .into_iter()
                .find(|candidate| candidate != &id)
                .expect("recovered draft belongs to the child");
            let snapshot = root.group.read(cx).latest.as_ref().unwrap();
            assert!(
                snapshot
                    .documents
                    .iter()
                    .find(|cache| cache.id == recovered)
                    .unwrap()
                    .document
                    .content_for_save()
                    .contains("view-only recovery")
            );
            let editor = root.group.read(cx).members[&child].editor.clone();
            assert_eq!(editor.read(cx).document_id(), Some(recovered.clone()));
            editor.update(cx, |editor, cx| {
                editor.submit(
                    false,
                    move |client| {
                        client
                            .editor
                            .close_document(
                                &recovered,
                                client_state::DocumentCloseDisposition::DiscardChanges,
                            )
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    },
                    cx,
                );
            });
            eprintln!("SMOKE child recovery preserves its draft and ownership OK");
        })
        .unwrap();
        wait_for(&this, cx, None).await;
        let (child, closing_child_handle) = this
            .update(cx, |root, cx| {
                let snapshot = root.group.read(cx).latest.as_ref().unwrap();
                assert!(
                    snapshot
                        .documents
                        .iter()
                        .find(|doc| doc.id == id)
                        .unwrap()
                        .document
                        .content_for_save()
                        .contains("smoke edit")
                );
                let child = *root
                    .group
                    .read(cx)
                    .members
                    .keys()
                    .find(|id| **id != 0)
                    .unwrap();
                root.transfer_tab(
                    child,
                    0,
                    ZonePosition::Main,
                    PanelTab::Document(id.clone()),
                    cx,
                );
                eprintln!("SMOKE shared edited content and redock OK");
                let handle = root.group.read(cx).members[&child].handle;
                let editor = root.group.read(cx).members[&child].editor.clone();
                // UIへの応答前にcloseを要求しても、新しいタブを子に残さない。
                editor.update(cx, |editor, cx| {
                    editor.submit(
                        false,
                        |client| {
                            client.editor.new_document();
                            Ok(())
                        },
                        cx,
                    );
                });
                (child, handle)
            })
            .unwrap();
        verify_close_and_persistence(
            &this,
            handle,
            id,
            shared_path,
            shared_conversation,
            expected_documents,
            child,
            closing_child_handle,
            cx,
        )
        .await;
    })
    .detach();
}

mod conversation;
mod panels;
mod persistence;
mod smoke_drag;
mod support;

use conversation::{
    verify_conversation_switch_routes, verify_conversation_switch_with_detached_window,
};
use panels::verify_panel_layout_resize;
use persistence::verify_close_and_persistence;
#[cfg(target_os = "windows")]
use smoke_drag::{simulate_tab_drag, verify_drag_routes, verify_panel_drag_resize};
use support::wait_for;
