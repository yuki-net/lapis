use super::*;

#[test]
fn event_actions_are_limited_to_two() {
    let mut event = Event {
        id: 0,
        kind: "agent.input_required".into(),
        severity: Severity::Info,
        title: "Input required".into(),
        message: "Choose an action".into(),
        context: Context::default(),
        actions: vec![],
        occurred_at: SystemTime::now(),
        read: false,
    };
    event.set_actions((0..3).map(|index| Action {
        label: format!("Action {index}"),
        command: CommandId::new(format!("notification.action.{index}")),
    }));
    assert_eq!(event.actions().len(), Event::MAX_ACTIONS);
}

#[test]
fn repeated_events_have_distinct_ids_and_can_be_read_and_deleted() {
    let mut store = Store::default();
    let event = Event {
        id: 0,
        kind: "host.connection_lost".into(),
        severity: Severity::Error,
        title: "接続失敗".into(),
        message: "接続できません".into(),
        context: Context::default(),
        actions: vec![],
        occurred_at: SystemTime::now(),
        read: false,
    };
    let ids: Vec<_> = (0..5).map(|_| store.publish(event.clone())).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(store.events().len(), 5);
    store.set_read(ids[0], true);
    assert!(store.events()[0].read);
    store.delete(ids[0]);
    assert_eq!(store.events().len(), 4);
}

#[test]
fn publish_keeps_only_the_latest_history_entries() {
    let mut store = Store::default();
    let event = Event {
        id: 0,
        kind: "agent.task_completed".into(),
        severity: Severity::Info,
        title: "完了".into(),
        message: "処理が完了しました".into(),
        context: Context::default(),
        actions: Vec::new(),
        occurred_at: SystemTime::now(),
        read: false,
    };

    for _ in 0..=MAX_HISTORY {
        store.publish(event.clone());
    }

    assert_eq!(store.events().len(), MAX_HISTORY);
    assert_eq!(store.events().first().map(|event| event.id), Some(2));
    assert_eq!(
        store.events().last().map(|event| event.id),
        Some((MAX_HISTORY + 1) as u64)
    );
}

#[test]
fn publish_limits_actions_to_two() {
    let mut store = Store::default();
    let event = Event {
        id: 0,
        kind: "agent.input_required".into(),
        severity: Severity::Info,
        title: "入力待ち".into(),
        message: "確認が必要です".into(),
        context: Context::default(),
        actions: (0..3)
            .map(|index| Action {
                label: format!("action-{index}"),
                command: CommandId::new(format!("command-{index}")),
            })
            .collect(),
        occurred_at: SystemTime::now(),
        read: false,
    };

    let id = store.publish(event);
    let stored = store.events().iter().find(|event| event.id == id).unwrap();
    assert_eq!(stored.actions.len(), MAX_ACTIONS);
    assert_eq!(
        stored
            .actions
            .iter()
            .map(|action| action.command.as_str())
            .collect::<Vec<_>>(),
        ["command-0", "command-1"]
    );
}

#[test]
fn default_policy_uses_kind_not_severity() {
    assert!(popup_by_default(
        "host.connection_launcher_failed",
        Severity::Info
    ));
    assert!(!popup_by_default("agent.task_completed", Severity::Info));
    assert!(!popup_by_default("unknown", Severity::Warning));
    assert!(popup_by_default("unknown", Severity::Error));
}

struct Empty;
impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut GpuiContext<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn history_is_shared_and_popup_targets_only_the_active_window(cx: &mut gpui::TestAppContext) {
    let first = cx.add_window(|_, _| Empty);
    let second = cx.add_window(|_, _| Empty);
    let first_id = first
        .update(cx, |_, window, _| {
            window.activate_window();
            window.window_handle().window_id()
        })
        .unwrap();
    let second_id = second
        .update(cx, |_, window, _| window.window_handle().window_id())
        .unwrap();
    cx.update(|cx| {
        for _ in 0..5 {
            publish_error(
                cx,
                "host.connection_launcher_failed",
                "失敗",
                "接続できません".into(),
            );
        }
        let store = cx.global::<Store>();
        assert_eq!(store.events().len(), 5);
        assert_eq!(
            store
                .popups_for(first_id)
                .iter()
                .map(|event| event.id)
                .collect::<Vec<_>>(),
            [5, 4, 3]
        );
        assert!(store.popups_for(second_id).is_empty());
    });
    first
        .update(cx, |_, _, cx| {
            assert_eq!(cx.global::<Store>().events().len(), 5)
        })
        .unwrap();
    second
        .update(cx, |_, _, cx| {
            assert_eq!(cx.global::<Store>().events().len(), 5);
            let id = cx.global::<Store>().events()[4].id;
            cx.global_mut::<Store>().dismiss_popup(id);
            assert_eq!(cx.global::<Store>().events().len(), 5);
            assert_eq!(
                cx.global::<Store>()
                    .popups_for(first_id)
                    .iter()
                    .map(|event| event.id)
                    .collect::<Vec<_>>(),
                [4, 3, 2]
            );
        })
        .unwrap();
}

#[test]
fn notification_labels_exist_in_both_locales_and_time_is_local() {
    let mut locale = crate::localization::Localizer::bundled();
    for locale_id in ["en-US", "ja-JP"] {
        assert!(locale.set_active(&protocol_types::localization::LocaleId::new(locale_id)));
        for key in [
            "notification.empty",
            "notification.unread",
            "notification.mark-read",
            "notification.mark-unread",
            "notification.delete",
            "notification.close",
            "notification.severity.info",
            "notification.severity.warning",
            "notification.severity.error",
            "notification.error.window",
            "notification.error.host-launch",
            "notification.error.persistence",
        ] {
            assert_ne!(
                locale.resolve(&protocol_types::localization::MessageId::new(key)),
                key
            );
        }
        let empty = locale.resolve(&protocol_types::localization::MessageId::new(
            "notification.empty",
        ));
        assert_eq!(
            empty,
            if locale_id == "ja-JP" {
                "通知はありません"
            } else {
                "No notifications"
            }
        );
    }
    let now = SystemTime::now();
    let expected = chrono::DateTime::<chrono::Local>::from(now)
        .format("%H:%M")
        .to_string();
    assert_eq!(local_time(now), expected);
    assert!(!local_time(now).contains("UTC"));
}
