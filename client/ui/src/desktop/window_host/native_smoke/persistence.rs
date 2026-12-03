use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn verify_close_and_persistence(
    this: &WeakEntity<DesktopRoot>,
    handle: gpui::AnyWindowHandle,
    id: DocumentId,
    shared_path: std::path::PathBuf,
    shared_conversation: protocol_types::editor_core::ConversationId,
    expected_documents: Vec<DocumentId>,
    child: HostId,
    closing_child_handle: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    // 永続化境界で失敗させ、実Runtimeのcloseと全Windowへの反映を検証する。
    let recorded = std::sync::Arc::new(std::sync::Mutex::new(None));
    let original_conversation = this
        .update(cx, |root, _| {
            let recorded = recorded.clone();
            root.worker.request(move |client| {
                let recording = client_state::ConversationSession::new(
                    std::sync::Arc::new(SmokeRecordingConversation {
                        inner: client.conversation.repository(),
                        saved: recorded.clone(),
                    }),
                    client.editor.snapshot(),
                );
                let original = std::mem::replace(&mut client.conversation, recording);
                Ok((original, recorded))
            })
        })
        .unwrap();
    let (_original_conversation, recorded) = wait_client(original_conversation).await.unwrap();
    let barrier = this
        .update(cx, |root, _| root.worker.request(|_| Ok(())))
        .unwrap();
    wait_client(barrier).await.unwrap();
    *recorded.lock().unwrap() = None;
    this.update(cx, |root, cx| {
        root.group.update(cx, |group, cx| {
            group.synchronization_required = true;
            cx.notify();
        });
        root.shell.update(cx, |shell, cx| {
            shell.toggle_zone(ZonePosition::Bottom, cx);
        });
        root.schedule_persist(cx);
    })
    .unwrap();
    crate::timer::Timer::after(std::time::Duration::from_millis(700)).await;
    let barrier = this
        .update(cx, |root, _| root.worker.request(|_| Ok(())))
        .unwrap();
    wait_client(barrier).await.unwrap();
    assert!(recorded.lock().unwrap().is_none());
    let reconciled = this
        .update(cx, |root, _| {
            root.worker
                .request(|client| Ok(client.reconcile_snapshot()))
        })
        .unwrap();
    let reconciled = wait_client(reconciled).await.unwrap();
    this.update(cx, |root, cx| {
        root.group
            .update(cx, |group, cx| group.publish_reconciled(reconciled, cx));
        root.schedule_persist(cx);
    })
    .unwrap();
    crate::timer::Timer::after(std::time::Duration::from_millis(700)).await;
    let barrier = this
        .update(cx, |root, _| root.worker.request(|_| Ok(())))
        .unwrap();
    wait_client(barrier).await.unwrap();
    let saved_view = recorded
        .lock()
        .unwrap()
        .clone()
        .expect("persistence must be retried after the synchronization latch is cleared");
    this.update(cx, |root, cx| {
        let expected = root.persisted_view(cx).layout;
        let active = saved_view
            .1
            .iter()
            .find(|record| Some(&record.id) == saved_view.2.as_ref())
            .expect("recorded active conversation");
        assert_eq!(active.view, expected);
        eprintln!("SMOKE deferred view persistence retries after reconciliation OK");
    })
    .unwrap();
    let saved_conversation = this
        .update(cx, |root, _| {
            root.worker.request(|client| {
                let failing = client_state::ConversationSession::new(
                    std::sync::Arc::new(SmokeFailConversation),
                    client.editor.snapshot(),
                );
                let original = std::mem::replace(&mut client.conversation, failing);
                Ok((original, client.snapshot()?))
            })
        })
        .unwrap();
    let (saved_conversation, stale_snapshot) = wait_client(saved_conversation).await.unwrap();
    closing_child_handle
        .update(cx, |_, window, cx| {
            this.update(cx, |root, cx| {
                root.close_hosts(child, None, window, cx);
                assert!(root.group.read(cx).closing);
                root.close_hosts(child, None, window, cx);
                root.close_application(window, cx);
                assert!(root.group.read(cx).closing);
                eprintln!("SMOKE concurrent Close and Quit rejected OK");
            })
        })
        .unwrap()
        .unwrap();
    wait_for(this, cx, None).await;
    this.update(cx, |root, cx| {
        let group = root.group.read(cx);
        assert!(!group.closing);
        assert_eq!(group.members.len(), 2);
        assert!(group.documents(child).is_empty());
        assert!(
            group.members[&child]
                .editor
                .read(cx)
                .document_id()
                .is_none()
        );
        assert!(
            group
                .latest
                .as_ref()
                .unwrap()
                .document_owners
                .values()
                .all(|owner| *owner != child)
        );
        assert!(group.status.contains("smoke view persistence failure"));
        eprintln!("SMOKE committed close survives view persistence failure in all windows OK");
    })
    .unwrap();
    // closeより前の応答が遅れて届いても、ShellとEditorを過去へ戻さない。
    let closed = stale_snapshot
        .tabs
        .iter()
        .find(|tab| stale_snapshot.document_owners.get(&tab.id) == Some(&child))
        .unwrap()
        .id
        .clone();
    this.update(cx, |root, cx| {
        let editors = root
            .group
            .read(cx)
            .members
            .values()
            .map(|member| member.editor.clone())
            .collect::<Vec<_>>();
        for editor in editors {
            editor.update(cx, |_, cx| {
                cx.emit(EditorEvent::Snapshot(Box::new(stale_snapshot.clone())));
                cx.emit(EditorEvent::Idle);
            });
        }
    })
    .unwrap();
    wait_for(this, cx, None).await;
    this.update(cx, |root, cx| {
        let group = root.group.read(cx);
        assert!(
            !group
                .layout
                .tabs
                .contains_key(&PanelTab::Document(closed.clone()))
        );
        for member in group.members.values() {
            assert_ne!(member.editor.read(cx).document_id().as_ref(), Some(&closed));
            assert!(
                member
                    .shell
                    .read(cx)
                    .shell
                    .panels()
                    .iter()
                    .all(|panel| !panel.contains(&PanelTab::Document(closed.clone())))
            );
        }
        eprintln!("SMOKE delayed responses keep all editors and shells synchronized OK");
    })
    .unwrap();
    let restored = this
        .update(cx, |root, _| {
            root.worker.request(move |client| {
                client.conversation = saved_conversation;
                Ok(())
            })
        })
        .unwrap();
    wait_client(restored).await.unwrap();
    #[cfg(debug_assertions)]
    let closing_inspector = std::env::var_os("SNOWFAIRY_INSPECTOR_SMOKE")
        .map(|_| crate::devtools::native_smoke::open_for_target(closing_child_handle, cx));
    closing_child_handle
        .update(cx, |_, window, cx| {
            this.update(cx, |root, cx| root.close_hosts(child, None, window, cx))
        })
        .unwrap()
        .unwrap();
    wait_for(this, cx, None).await;
    #[cfg(debug_assertions)]
    if let Some(viewer) = closing_inspector {
        assert!(viewer.update(cx, |_, _, _| ()).is_err());
        eprintln!("INSPECTOR_NATIVE_TARGET_CLOSE_PASS");
    }
    this.update(cx, |root, cx| {
        assert_eq!(root.group.read(cx).members.len(), 1);
        assert_eq!(
            root.group.read(cx).latest.as_ref().unwrap().tabs.len(),
            expected_documents.len()
        );
        assert!(
            root.group
                .read(cx)
                .latest
                .as_ref()
                .unwrap()
                .tabs
                .iter()
                .all(|tab| expected_documents.contains(&tab.id))
        );
        assert!(
            root.group
                .read(cx)
                .latest
                .as_ref()
                .unwrap()
                .tabs
                .iter()
                .all(|tab| root.group.read(cx).documents(ROOT_HOST).contains(&tab.id))
        );
        assert!(root.group.read(cx).documents(0).contains(&id));
        root.detach_tab(0, PanelTab::Document(id.clone()), cx);
        eprintln!("SMOKE empty child close and regeneration OK");
        let child = *root
            .group
            .read(cx)
            .members
            .keys()
            .find(|id| **id != 0)
            .unwrap();
        let editor = root.group.read(cx).members[&child].editor.clone();
        editor.update(cx, |editor, cx| {
            editor.submit(
                false,
                |client| {
                    client
                        .editor
                        .save_document()
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                },
                cx,
            );
        });
    })
    .unwrap();
    wait_for(this, cx, None).await;
    #[cfg(target_os = "windows")]
    verify_drag_routes(this, handle, &id, cx).await;
    handle
        .update(cx, |_, window, cx| {
            this.update(cx, |root, cx| {
                root.command(UiCommand::NewWindow, window, cx)
            })
        })
        .unwrap()
        .unwrap();
    // NewWindowはworker完了後に開くため、独立Root生成を待ってから検査する。
    wait_for(this, cx, Some(3)).await;
    let (handle, peer) = this
        .update(cx, |root, cx| {
            let own_id = cx.entity_id();
            let own_group = root.group.entity_id();
            let mut peer = None;
            for handle in cx.windows() {
                let found = handle
                    .update(cx, |view, window, cx| {
                        let Ok(entity) = view.downcast::<DesktopRoot>() else {
                            return None;
                        };
                        if entity.entity_id() == own_id {
                            return None;
                        }
                        entity.update(cx, |other, cx| {
                            assert_ne!(other.group.entity_id(), own_group);
                            let before = other.group.read(cx).layout.tabs.len();
                            other.host_command(
                                0,
                                UiCommand::MoveTab(
                                    crate::shell::DraggedPanelTab {
                                        group: Some(own_group),
                                        source_host: 0,
                                        source_panel: crate::shell::PanelId::new(1),
                                        tab: PanelTab::Document(id.clone()),
                                    },
                                    crate::shell::PanelId::new(1),
                                ),
                                window,
                                cx,
                            );
                            assert_eq!(other.group.read(cx).layout.tabs.len(), before);
                        });
                        Some(entity)
                    })
                    .unwrap();
                if found.is_some() {
                    peer = found;
                }
            }
            (
                root.group.read(cx).members[&0].handle,
                peer.expect("independent root B"),
            )
        })
        .unwrap();
    #[cfg(target_os = "windows")]
    {
        let (source, source_shell, owner) = this
            .update(cx, |root, cx| {
                let owner = root.group.read(cx).layout.tabs[&PanelTab::Document(id.clone())].0;
                let member = &root.group.read(cx).members[&owner];
                (member.handle, member.shell.clone(), owner)
            })
            .unwrap();
        let (target, target_shell) = peer
            .update(cx, |root, cx| {
                (
                    root.group.read(cx).members[&ROOT_HOST].handle,
                    root.shell.clone(),
                )
            })
            .unwrap();
        simulate_tab_drag(
            this,
            &source_shell,
            source,
            false,
            Some((target, &target_shell)),
            cx,
        )
        .await;
        wait_for(this, cx, None).await;
        this.update(cx, |root, cx| {
            assert_eq!(
                root.group.read(cx).layout.tabs[&PanelTab::Document(id.clone())].0,
                owner
            );
            assert_eq!(root.group.read(cx).members.len(), 2);
            eprintln!("SMOKE native foreign Window drop keeps source tab OK");
        })
        .unwrap();
    }
    #[cfg(debug_assertions)]
    let peer_inspector = if std::env::var_os("SNOWFAIRY_INSPECTOR_SMOKE").is_some() {
        let targets = this
            .update(cx, |root, cx| {
                root.group
                    .read(cx)
                    .members
                    .values()
                    .map(|member| member.handle)
                    .collect::<Vec<_>>()
            })
            .unwrap();
        for target in targets {
            crate::devtools::native_smoke::open_for_target(target, cx);
        }
        let target = peer
            .update(cx, |root, cx| {
                root.group.read(cx).members[&ROOT_HOST].handle
            })
            .unwrap();
        Some(crate::devtools::native_smoke::open_for_target(target, cx))
    } else {
        None
    };
    #[cfg(not(debug_assertions))]
    let peer_inspector: Option<gpui::AnyWindowHandle> = None;
    let remaining_windows = 1 + usize::from(peer_inspector.is_some());
    handle
        .update(cx, |_, window, cx| {
            this.update(cx, |root, cx| root.close_hosts(0, None, window, cx))
        })
        .unwrap()
        .unwrap();
    wait_for(&peer.downgrade(), cx, Some(remaining_windows)).await;
    let handle = peer
        .update(cx, |other, cx| {
            assert_eq!(other.group.read(cx).members.len(), 1);
            assert_eq!(cx.windows().len(), remaining_windows);
            other.group.read(cx).members[&0].handle
        })
        .unwrap();
    eprintln!("SMOKE independent group, foreign transfer rejection and root cascade OK");
    if let Some(viewer) = peer_inspector {
        viewer
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        wait_for(&peer.downgrade(), cx, Some(1)).await;
        eprintln!("INSPECTOR_NATIVE_ROOT_CASCADE_PASS");
    }
    let peer_path = shared_path.clone();
    let peer_conversation = shared_conversation.clone();
    peer.update(cx, |other, cx| {
        other.editor.update(cx, |editor, cx| {
            editor.submit(
                false,
                move |client| {
                    client
                        .conversation
                        .switch(&peer_conversation, &mut client.editor)
                        .map_err(|e| e.to_string())?;
                    client
                        .editor
                        .open_path(peer_path)
                        .map_err(|e| e.to_string())
                },
                cx,
            );
        });
    })
    .unwrap();
    wait_for(&peer.downgrade(), cx, None).await;
    handle
        .update(cx, |_, window, cx| {
            peer.update(cx, |other, cx| {
                let id = other.editor.read(cx).document_id().unwrap();
                other.detach_tab(0, PanelTab::Document(id), cx);
                other.command(UiCommand::NewWindow, window, cx);
            })
        })
        .unwrap();
    wait_for(&peer.downgrade(), cx, Some(3)).await;
    let shared_peer = peer
        .update(cx, |_, cx| {
            let own = cx.entity_id();
            cx.windows()
                .into_iter()
                .find_map(|window| {
                    window
                        .update(cx, |view, _, cx| {
                            let entity = view.downcast::<DesktopRoot>().ok()?;
                            if entity.entity_id() == own {
                                return None;
                            }
                            let path = shared_path.clone();
                            let conversation = shared_conversation.clone();
                            entity.update(cx, |other, cx| {
                                other.editor.update(cx, |editor, cx| {
                                    editor.submit(
                                        false,
                                        move |client| {
                                            client
                                                .conversation
                                                .switch(&conversation, &mut client.editor)
                                                .map_err(|e| e.to_string())?;
                                            client.editor.open_path(path).map_err(|e| e.to_string())
                                        },
                                        cx,
                                    );
                                })
                            });
                            Some(entity)
                        })
                        .unwrap()
                })
                .unwrap()
        })
        .unwrap();
    wait_for(&shared_peer.downgrade(), cx, Some(3)).await;
    shared_peer
        .update(cx, |other, cx| {
            assert_eq!(other.editor.read(cx).document_id(), Some(id.clone()))
        })
        .unwrap();
    #[cfg(all(target_os = "windows", debug_assertions))]
    if std::env::var_os("SNOWFAIRY_INSPECTOR_SMOKE").is_some() {
        crate::devtools::native_smoke::check_toolbar_hit_test_for_target(handle, cx).await;
    }
    handle
        .update(cx, |_, window, cx| {
            peer.update(cx, |other, cx| other.close_application(window, cx))
        })
        .unwrap();
    eprintln!("SMOKE Quit of multiple groups requested; process must exit");
    eprintln!("WINDOW_HOST_SMOKE_PASS");
}
