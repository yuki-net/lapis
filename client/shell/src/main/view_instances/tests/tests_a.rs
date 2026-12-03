use super::*;

#[gpui::test]
fn declared_view_rekeys_existing_instance_and_preserves_resource(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
        let lifecycle = Rc::new(RefCell::new(RecordingLifecycle::default()));
        let document = cx.new(|_| Empty);
        let shell = cx.new(|cx| {
            let mut shell = Shell::new(
                document.into(),
                HashMap::new(),
                crate::test_support::registry(),
                cx,
            );
            shell.configure_view_lifecycles(lifecycle.clone(), ViewId::new(id::VIEW_TERMINAL), cx);
            shell
        });
        shell.update(cx, |shell, cx| {
            let old = ViewId::new(id::VIEW_TERMINAL);
            let new = ViewId::new("example.extension.view");
            shell.open_view_in_zone(ZonePosition::Bottom, old.clone(), cx);
            let tab = shell
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| tab.view_id() == Some(&old))
                .unwrap()
                .0;
            let instance = tab.instance_id();
            shell.rebind_tab_resource(&instance, Some("session".into()));
            let tab = shell
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| tab.instance_id() == instance)
                .unwrap()
                .0;
            shell.shell.layout.set_tab_pinned(&tab, true);
            let created = lifecycle.borrow().created.len();
            assert!(shell.rekey_extension_view(&old, &new, cx));
            let tab = shell
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| tab.instance_id() == instance)
                .unwrap()
                .0;
            assert_eq!(tab.view_id(), Some(&new));
            assert_eq!(tab.resource(), Some("session"));
            assert!(shell.shell.layout.tab_is_pinned(&tab));
            assert_eq!(lifecycle.borrow().created.len(), created);
            assert!(lifecycle.borrow().closed.is_empty());
            assert_eq!(shell.feature_registry.resolve_view(&old), new);
            assert!(!shell.rekey_extension_view(&new, &ViewId::new(id::VIEW_FILES), cx));
            assert_eq!(tab.view_id(), Some(&new));
        });
    });
}

#[gpui::test]
fn declared_command_opens_tabs_only_while_view_is_available(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let lifecycle = Rc::new(RefCell::new(RecordingLifecycle::default()));
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        let mut shell = Shell::new(
            document.into(),
            HashMap::new(),
            crate::test_support::registry(),
            cx,
        );
        shell.configure_view_lifecycles(lifecycle.clone(), ViewId::new(id::VIEW_TERMINAL), cx);
        shell.set_extension_view_command(
            ViewId::new(id::VIEW_TERMINAL),
            Some("snowfairy.terminal.open".into()),
            ZonePosition::Right,
            true,
            cx,
        );
        shell
    });
    window
        .update(cx, |shell, window, cx| {
            shell.execute_command("snowfairy.terminal.open".into(), window, cx);
            shell.execute_command("snowfairy.terminal.open".into(), window, cx);
            let count = || {
                shell
                    .shell
                    .layout
                    .placements()
                    .iter()
                    .filter(|(tab, _)| {
                        tab.view_id()
                            .is_some_and(|v| v.as_str() == id::VIEW_TERMINAL)
                    })
                    .count()
            };
            assert_eq!(count(), 2);
            assert!(
                shell
                    .shell
                    .layout
                    .placements()
                    .iter()
                    .filter(|(tab, _)| tab
                        .view_id()
                        .is_some_and(|v| v.as_str() == id::VIEW_TERMINAL))
                    .all(|(_, panel)| shell.shell.layout.zone_for_panel(panel)
                        == Some(ZonePosition::Right))
            );
            shell.set_view_available(ViewId::new(id::VIEW_TERMINAL), false, cx);
            shell.execute_command("snowfairy.terminal.open".into(), window, cx);
            assert_eq!(
                shell
                    .shell
                    .layout
                    .placements()
                    .iter()
                    .filter(|(tab, _)| tab
                        .view_id()
                        .is_some_and(|v| v.as_str() == id::VIEW_TERMINAL))
                    .count(),
                2
            );
        })
        .unwrap();
}

#[gpui::test]
fn declared_instance_policy_reuses_existing_tabs_without_closing_them(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let lifecycle = Rc::new(RefCell::new(RecordingLifecycle::default()));
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        let mut shell = Shell::new(
            document.into(),
            HashMap::new(),
            crate::test_support::registry(),
            cx,
        );
        shell.configure_view_lifecycles(lifecycle.clone(), ViewId::new(id::VIEW_TERMINAL), cx);
        shell.set_extension_view_command(
            ViewId::new(id::VIEW_TERMINAL),
            Some("example.open".into()),
            ZonePosition::Bottom,
            false,
            cx,
        );
        shell
    });
    window
        .update(cx, |shell, window, cx| {
            shell.execute_command("example.open".into(), window, cx);
            shell.execute_command("example.open".into(), window, cx);
            let count = |shell: &Shell| {
                shell
                    .shell
                    .layout
                    .placements()
                    .iter()
                    .filter(|(tab, _)| {
                        tab.view_id()
                            .is_some_and(|v| v.as_str() == id::VIEW_TERMINAL)
                    })
                    .count()
            };
            assert_eq!(count(shell), 1);
            shell.set_extension_view_command(
                ViewId::new(id::VIEW_TERMINAL),
                Some("example.open".into()),
                ZonePosition::Bottom,
                true,
                cx,
            );
            shell.execute_command("example.open".into(), window, cx);
            assert_eq!(count(shell), 2);
            let instance = shell
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| {
                    tab.view_id()
                        .is_some_and(|v| v.as_str() == id::VIEW_TERMINAL)
                })
                .unwrap()
                .0
                .instance_id();
            shell.rebind_tab_resource(&instance, Some("preserved-resource".into()));
            shell.set_extension_view_command(
                ViewId::new(id::VIEW_TERMINAL),
                Some("example.open".into()),
                ZonePosition::Bottom,
                false,
                cx,
            );
            shell.execute_command("example.open".into(), window, cx);
            assert_eq!(count(shell), 2);
            assert!(
                shell
                    .shell
                    .layout
                    .placements()
                    .iter()
                    .any(|(tab, _)| tab.instance_id() == instance
                        && tab.resource() == Some("preserved-resource"))
            );
            assert!(lifecycle.borrow().closed.is_empty());
        })
        .unwrap();
}

#[gpui::test]
fn unbound_restored_resource_requires_confirmation_until_status_is_known(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
        let lifecycle = Rc::new(RefCell::new(RecordingLifecycle::default()));
        let document = cx.new(|_| Empty);
        let shell = cx.new(|cx| {
            let mut shell = Shell::new(
                document.into(),
                HashMap::new(),
                crate::test_support::registry(),
                cx,
            );
            let view = ViewId::new(id::VIEW_TERMINAL);
            shell.set_view_available(view.clone(), false, cx);
            shell.configure_view_lifecycles(lifecycle, view, cx);
            shell
        });
        shell.update(cx, |shell, cx| {
            let view = ViewId::new(id::VIEW_TERMINAL);
            let tab = PanelTab::external(view.clone(), "restored:one", Some("resource".into()));
            shell
                .shell
                .layout
                .open_tab(ZonePosition::Bottom, tab.clone())
                .unwrap();
            assert!(shell.tool_close_requires_confirmation(&tab, cx));
            assert!(shell.running_work_requires_confirmation(cx));
            shell.set_view_available(view, true, cx);
            assert!(!shell.tool_close_requires_confirmation(&tab, cx));
        });
    });
}

#[gpui::test]
fn window_close_detects_running_work_even_when_tab_is_pinned(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        );
        let lifecycle = Rc::new(RefCell::new(RecordingLifecycle {
            requires_confirmation: true,
            ..Default::default()
        }));
        let document = cx.new(|_| Empty);
        let shell = cx.new(|cx| {
            let mut shell = Shell::new(
                document.into(),
                HashMap::new(),
                crate::test_support::registry(),
                cx,
            );
            shell.configure_view_lifecycles(lifecycle.clone(), ViewId::new(id::VIEW_TERMINAL), cx);
            shell
        });
        shell.update(cx, |shell, cx| {
            assert!(!shell.running_work_requires_confirmation(cx));
            shell.open_view_in_zone(ZonePosition::Bottom, ViewId::new(id::VIEW_TERMINAL), cx);
            let tab = shell
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| {
                    tab.view_id()
                        .is_some_and(|v| v.as_str() == id::VIEW_TERMINAL)
                })
                .unwrap()
                .0;
            shell.shell.layout.set_tab_pinned(&tab, true);
            assert!(shell.running_work_requires_confirmation(cx));
            lifecycle.borrow_mut().requires_confirmation = false;
            assert!(!shell.running_work_requires_confirmation(cx));
        });
    });
}

#[gpui::test]
fn closing_running_resource_can_be_cancelled(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    let lifecycle = Rc::new(RefCell::new(RecordingLifecycle {
        requires_confirmation: true,
        ..Default::default()
    }));
    let window = cx.add_window(|_, cx| {
        let document = cx.new(|_| Empty);
        let mut shell = Shell::new(
            document.into(),
            HashMap::new(),
            crate::test_support::registry(),
            cx,
        );
        shell.configure_view_lifecycles(lifecycle.clone(), ViewId::new(id::VIEW_TERMINAL), cx);
        shell
    });
    let (panel, tab, cancel, confirm) = window
        .update(cx, |shell, window, cx| {
            shell.open_view_in_zone(ZonePosition::Bottom, ViewId::new(id::VIEW_TERMINAL), cx);
            let (tab, panel) = shell
                .shell
                .layout
                .placements()
                .into_iter()
                .find(|(tab, _)| {
                    tab.view_id()
                        .is_some_and(|view| view.as_str() == id::VIEW_TERMINAL)
                })
                .unwrap();
            let labels = (
                shell.t("tab.close-resource.cancel"),
                shell.t("tab.close-resource.confirm"),
            );
            shell.close_tab_in_panel(panel.clone(), ZonePosition::Bottom, tab.clone(), window, cx);
            (panel, tab, labels.0, labels.1)
        })
        .unwrap();
    cx.simulate_prompt_answer(&cancel);
    cx.run_until_parked();
    assert!(
        window
            .read_with(cx, |shell, _| shell
                .shell
                .layout
                .panel_for_tab(&tab)
                .is_some())
            .unwrap()
    );
    assert!(lifecycle.borrow().closed.is_empty());

    window
        .update(cx, |shell, window, cx| {
            shell.close_tab_in_panel(panel.clone(), ZonePosition::Bottom, tab.clone(), window, cx);
        })
        .unwrap();
    cx.simulate_prompt_answer(&confirm);
    cx.run_until_parked();
    assert!(
        window
            .read_with(cx, |shell, _| shell
                .shell
                .layout
                .panel_for_tab(&tab)
                .is_none())
            .unwrap()
    );
    assert_eq!(lifecycle.borrow().closed, vec![tab.instance_id()]);
}
