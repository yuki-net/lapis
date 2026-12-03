use crate::time::SystemTime;

use gpui::{App, Context as GpuiContext, Render, Subscription, Window, div, prelude::*};
use protocol_types::extension_ui::CommandId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub origin: Option<String>,
    pub host: Option<String>,
    pub workspace: Option<String>,
    pub task: Option<String>,
    pub worktree: Option<String>,
    pub session: Option<String>,
    pub resource: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub label: String,
    pub command: CommandId,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub id: u64,
    pub kind: String,
    pub severity: Severity,
    pub title: String,
    pub message: String,
    pub context: Context,
    actions: Vec<Action>,
    pub occurred_at: SystemTime,
    pub read: bool,
}

impl Event {
    pub const MAX_ACTIONS: usize = 2;

    pub fn actions(&self) -> &[Action] {
        &self.actions
    }

    pub fn set_actions(&mut self, actions: impl IntoIterator<Item = Action>) {
        self.actions = actions.into_iter().take(Self::MAX_ACTIONS).collect();
    }
}

#[derive(Default)]
pub struct Store {
    next_id: u64,
    events: Vec<Event>,
    popups: Vec<(u64, gpui::WindowId)>,
}

impl gpui::Global for Store {}

const MAX_ACTIONS: usize = 2;
const MAX_HISTORY: usize = 200;

impl Severity {
    pub fn label(self, locale: &crate::localization::Localizer) -> String {
        let key = match self {
            Self::Info => "notification.severity.info",
            Self::Warning => "notification.severity.warning",
            Self::Error => "notification.severity.error",
        };
        locale.resolve(&protocol_types::localization::MessageId::new(key))
    }
}

impl Store {
    fn publish(&mut self, mut event: Event) -> u64 {
        event.actions.truncate(MAX_ACTIONS);
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("notification ID exhausted");
        event.id = self.next_id;
        event.read = false;
        self.events.push(event);
        if self.events.len() > MAX_HISTORY {
            let removed = self.events.remove(0).id;
            self.dismiss_popup(removed);
        }
        self.next_id
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn set_read(&mut self, id: u64, read: bool) {
        if let Some(event) = self.events.iter_mut().find(|event| event.id == id) {
            event.read = read;
        }
    }

    pub fn delete(&mut self, id: u64) {
        self.events.retain(|event| event.id != id);
        self.dismiss_popup(id);
    }

    pub fn popups_for(&self, window: gpui::WindowId) -> Vec<&Event> {
        self.popups
            .iter()
            .rev()
            .filter(|(_, target)| *target == window)
            .take(3)
            .filter_map(|(id, _)| self.events.iter().find(|event| event.id == *id))
            .collect()
    }

    pub fn dismiss_popup(&mut self, id: u64) {
        self.popups.retain(|(current, _)| *current != id);
    }
}

pub fn popup_by_default(kind: &str, severity: Severity) -> bool {
    matches!(
        kind,
        "host.connection_launcher_failed"
            | "window.creation_failed"
            | "workspace.persistence_failed"
    ) || severity == Severity::Error
}

#[cfg_attr(target_family = "wasm", allow(clippy::let_unit_value))]
pub fn publish(cx: &mut App, event: Event) {
    let target = cx.active_window().map(|window| window.window_id());
    let show_popup = popup_by_default(&event.kind, event.severity);
    let store = cx.default_global::<Store>();
    let id = store.publish(event);
    if show_popup && let Some(window) = target {
        store.popups.push((id, window));
        cx.spawn(async move |cx| {
            crate::timer::Timer::after(std::time::Duration::from_secs(6)).await;
            let _ = cx.update(|cx| {
                if cx
                    .global::<Store>()
                    .popups
                    .iter()
                    .any(|(current, _)| *current == id)
                {
                    cx.global_mut::<Store>().dismiss_popup(id);
                }
            });
        })
        .detach();
    }
}

pub fn publish_error(cx: &mut App, kind: &str, title: &str, message: String) {
    publish(
        cx,
        Event {
            id: 0,
            kind: kind.into(),
            severity: Severity::Error,
            title: title.into(),
            message,
            context: Context::default(),
            actions: Vec::new(),
            occurred_at: SystemTime::now(),
            read: false,
        },
    );
}

type CommandExecutor = std::rc::Rc<dyn Fn(CommandId, &mut Window, &mut App)>;

pub struct Center {
    _subscription: Subscription,
    execute: CommandExecutor,
    locale: crate::localization::Localizer,
}

impl Center {
    pub fn set_locale_packs(
        &mut self,
        packs: &[protocol_types::localization::LocalePack],
        locale: &protocol_types::localization::LocaleId,
        cx: &mut GpuiContext<Self>,
    ) {
        let _ = self.locale.replace_external(packs);
        let _ = self.locale.set_active(locale);
        cx.notify();
    }
    pub fn new(execute: CommandExecutor, cx: &mut GpuiContext<Self>) -> Self {
        cx.default_global::<Store>();
        Self {
            _subscription: cx.observe_global::<Store>(|_, cx| cx.notify()),
            execute,
            locale: crate::localization::Localizer::bundled(),
        }
    }

    pub fn set_locale(
        &mut self,
        locale: &protocol_types::localization::LocaleId,
        cx: &mut GpuiContext<Self>,
    ) {
        self.locale.set_active(locale);
        cx.notify();
    }
}

impl Render for Center {
    fn render(&mut self, _: &mut Window, cx: &mut GpuiContext<Self>) -> impl IntoElement {
        let events = cx
            .global::<Store>()
            .events()
            .iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>();
        let execute = self.execute.clone();
        let empty = events.is_empty();
        let resolve = |key: &str| {
            self.locale
                .resolve(&protocol_types::localization::MessageId::new(key))
        };
        let empty_label = resolve("notification.empty");
        let unread = resolve("notification.unread");
        let mark_read = resolve("notification.mark-read");
        let mark_unread = resolve("notification.mark-unread");
        let delete = resolve("notification.delete");
        div()
            .flex()
            .flex_col()
            .gap_2()
            .py_2()
            .when(empty, |view| view.child(empty_label))
            .children(events.into_iter().map(|event| {
                let id = event.id;
                let time = local_time(event.occurred_at);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .border_1()
                    .border_color(crate::theme::colors(cx).border_default)
                    .child(format!(
                        "{} · {}{}",
                        time,
                        event.severity.label(&self.locale),
                        if event.read {
                            String::new()
                        } else {
                            format!(" · {unread}")
                        }
                    ))
                    .child(event.title)
                    .child(event.message)
                    .children(
                        event
                            .actions
                            .into_iter()
                            .enumerate()
                            .map(|(index, action)| {
                                let execute = execute.clone();
                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "notification-action-{id}-{index}"
                                    )))
                                    .cursor_pointer()
                                    .child(action.label)
                                    .on_click(move |_, window, cx| {
                                        execute(action.command.clone(), window, cx)
                                    })
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id(("notification-read", id))
                                    .cursor_pointer()
                                    .child(if event.read {
                                        mark_unread.clone()
                                    } else {
                                        mark_read.clone()
                                    })
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.global_mut::<Store>().set_read(id, !event.read);
                                    })),
                            )
                            .child(
                                div()
                                    .id(("notification-delete", id))
                                    .cursor_pointer()
                                    .child(delete.clone())
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        cx.global_mut::<Store>().delete(id);
                                    })),
                            ),
                    )
            }))
    }
}

fn local_time(time: SystemTime) -> String {
    let millis = time
        .duration_since(web_time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default();
    let local = chrono::DateTime::from_timestamp_millis(millis)
        .unwrap_or_default()
        .with_timezone(&chrono::Local);
    local.format("%H:%M").to_string()
}

#[cfg(test)]
mod tests;
