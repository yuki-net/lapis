use super::*;

pub(super) async fn verify_conversation_switch_with_detached_window(
    root: &WeakEntity<DesktopRoot>,
    _handle: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    let (a, b, before) = root
        .update(cx, |root, cx| {
            let group = root.group.read(cx);
            assert_eq!(group.members.len(), 2);
            let snapshot = group.latest.as_ref().unwrap();
            let a = snapshot.conversation.clone();
            let b = snapshot
                .conversations
                .iter()
                .find(|record| record.id != a)
                .unwrap()
                .id
                .clone();
            let before = group
                .members
                .iter()
                .map(|(id, member)| {
                    (
                        *id,
                        member.shell.read(cx).view_state(),
                        member.editor.read(cx).document_id(),
                    )
                })
                .collect::<Vec<_>>();
            (a, b, before)
        })
        .unwrap();
    for conversation in [&b, &a] {
        root.update(cx, |root, cx| {
            root.handle_conversation_event(
                crate::features::conversation::ConversationEvent::Switch(conversation.clone()),
                cx,
            );
        })
        .unwrap();
        wait_for(root, cx, Some(2)).await;
        root.update(cx, |root, cx| {
            let group = root.group.read(cx);
            assert_eq!(group.latest.as_ref().unwrap().conversation, *conversation);
            for (id, layout, document) in &before {
                assert_eq!(group.members[id].shell.read(cx).view_state(), *layout);
                assert_eq!(group.members[id].editor.read(cx).document_id(), *document);
            }
        })
        .unwrap();
    }
    // 同じ入口でも終了中・再同期中の会話切替は引き続き拒否する。
    for closing in [true, false] {
        root.update(cx, |root, cx| {
            root.group.update(cx, |group, _| {
                group.closing = closing;
                group.synchronization_required = !closing;
            });
            root.handle_conversation_event(
                crate::features::conversation::ConversationEvent::Switch(b.clone()),
                cx,
            );
            assert_eq!(root.group.read(cx).latest.as_ref().unwrap().conversation, a);
            root.group.update(cx, |group, _| {
                group.closing = false;
                group.synchronization_required = false;
            });
        })
        .unwrap();
    }
    eprintln!(
        "SMOKE Conversation list switch preserves both windows; closing and resync guards remain effective OK"
    );
}

pub(super) async fn verify_conversation_switch_routes(
    root: &WeakEntity<DesktopRoot>,
    handle: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
) {
    let (original_layout, _) = root
        .update(cx, |root, cx| {
            let original_layout = root.shell.update(cx, |shell, cx| {
                let original = shell.shell.layout.clone();
                let main = shell
                    .shell
                    .layout
                    .first_panel_in_zone(ZonePosition::Left)
                    .unwrap();
                let first = crate::shell::PanelTab::tool(crate::features::id::VIEW_PREVIEW);
                let second = crate::shell::PanelTab::tool(crate::features::id::VIEW_SEARCH);
                let source = shell
                    .shell
                    .layout
                    .open_tab(ZonePosition::Left, first.clone())
                    .unwrap();
                let extra = shell
                    .shell
                    .layout
                    .drop_tab(
                        &source,
                        &first,
                        &crate::shell::PanelDrop::Edge {
                            panel: main,
                            edge: crate::shell::PanelEdge::Right,
                        },
                        (800.0, 600.0),
                        crate::time::Instant::now(),
                    )
                    .unwrap();
                let source = shell
                    .shell
                    .layout
                    .open_tab(ZonePosition::Left, second.clone())
                    .unwrap();
                shell
                    .shell
                    .layout
                    .drop_tab(
                        &source,
                        &second,
                        &crate::shell::PanelDrop::Edge {
                            panel: extra,
                            edge: crate::shell::PanelEdge::Right,
                        },
                        (800.0, 600.0),
                        crate::time::Instant::now(),
                    )
                    .unwrap();
                cx.notify();
                original
            });
            (original_layout, ())
        })
        .unwrap();
    let setup = root
        .update(cx, |root, cx| {
            let view = root.persisted_view(cx);
            root.worker.request(move |client| {
                client.persist_view(view)?;
                let a = client.conversation.active_id().clone();
                let project = client.conversation.projects()[0].id().clone();
                let path = client.editor.workspace_root().unwrap().to_owned();
                let b = client
                    .conversation
                    .create_conversation(&mut client.editor, &project, path, None)
                    .map_err(|error| error.to_string())?;
                client
                    .conversation
                    .switch(&a, &mut client.editor)
                    .map_err(|error| error.to_string())?;
                Ok((a, b, client.snapshot()?))
            })
        })
        .unwrap();
    let (a, b, snapshot) = wait_client(setup).await.unwrap();
    root.update(cx, |root, cx| {
        root.group
            .update(cx, |group, cx| group.publish(snapshot, cx));
        root.synchronize_group(cx);
    })
    .unwrap();
    wait_for(root, cx, Some(1)).await;
    let before = root
        .update(cx, |root, cx| {
            (
                root.shell.read(cx).view_state(),
                root.editor.read(cx).document_id(),
                root.group
                    .read(cx)
                    .latest
                    .as_ref()
                    .unwrap()
                    .workspace
                    .clone(),
            )
        })
        .unwrap();
    for selected in [&b, &a, &b] {
        handle
            .update(cx, |_, window, cx| {
                root.update(cx, |root, cx| {
                    root.command(UiCommand::SelectConversation(selected.clone()), window, cx)
                })
                .unwrap();
            })
            .unwrap();
        wait_for(root, cx, Some(1)).await;
        root.update(cx, |root, cx| {
            assert_eq!(
                root.group.read(cx).latest.as_ref().unwrap().conversation,
                *selected
            );
            assert_eq!(root.shell.read(cx).view_state(), before.0);
            assert_eq!(root.editor.read(cx).document_id(), before.1);
            assert_eq!(
                root.group.read(cx).latest.as_ref().unwrap().workspace,
                before.2
            );
        })
        .unwrap();
    }
    root.update(cx, |root, cx| {
        assert_eq!(root.group.read(cx).latest.as_ref().unwrap().conversation, a);
        eprintln!("SMOKE Conversation A/B/A switch round trip preserve Panel layouts OK");
        root.shell.update(cx, |shell, cx| {
            shell.shell.layout = original_layout;
            cx.notify();
        });
        root.schedule_persist(cx);
    })
    .unwrap();
}
