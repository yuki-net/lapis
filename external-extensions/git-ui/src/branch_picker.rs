use super::GitFeature;
use client_ui_kit::{
    components::{
        Icon, IconName, Popup, PopupPlacement, PopupScope, SearchInput, SearchInputEvent,
        header_button,
    },
    theme,
};
use ext_git_contract::GitAction;
use gpui::{
    Context, Entity, FocusHandle, Focusable, KeyDownEvent, Render, Subscription, Window, div,
    prelude::*, px,
};
use protocol_types::editor_core::WorkspaceId;
use std::collections::HashSet;

use model::{Branch, BranchRow, branch_rows, parse_branches};

mod model;
mod panel;

pub struct BranchPicker {
    git: Entity<GitFeature>,
    input: Entity<SearchInput>,
    open: bool,
    query: String,
    branches: Vec<Branch>,
    expanded_groups: HashSet<String>,
    local_open: bool,
    remote_open: bool,
    highlighted: Option<String>,
    pending_selection: Option<String>,
    context: Option<(WorkspaceId, String, String)>,
    generation: u64,
    loading: bool,
    error: Option<String>,
    previous_focus: Option<FocusHandle>,
    _subscriptions: Vec<Subscription>,
}

impl BranchPicker {
    pub fn new(git: Entity<GitFeature>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| SearchInput::new("ブランチを検索…", cx));
        let subscriptions =
            vec![
                cx.subscribe(&input, |this, _, event, cx| {
                    let SearchInputEvent::Changed(query) = event;
                    this.query = query.clone();
                    this.highlighted = None;
                    cx.notify();
                }),
                cx.observe_in(&git, window, |this, git, window, cx| {
                    let context = git.read(cx).header_context();
                    let message = git.read(cx).message.clone();
                    if this.pending_selection.as_deref().is_some_and(|name| {
                        context.as_ref().is_some_and(|context| context.2 == name)
                    }) {
                        this.dismiss(window, cx);
                    }
                    if this.context != context {
                        this.context = context;
                        this.generation = this.generation.wrapping_add(1);
                        this.branches.clear();
                        this.loading = false;
                        this.error = None;
                        if this.open {
                            this.reload(cx);
                        }
                    } else if this.pending_selection.is_some() && !message.is_empty() {
                        this.error = Some(message);
                    }
                    cx.notify();
                }),
            ];
        let context = git.read(cx).header_context();
        Self {
            git,
            input,
            open: false,
            query: String::new(),
            branches: Vec::new(),
            expanded_groups: HashSet::new(),
            local_open: true,
            remote_open: true,
            highlighted: None,
            pending_selection: None,
            context,
            generation: 0,
            loading: false,
            error: None,
            previous_focus: None,
            _subscriptions: subscriptions,
        }
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.generation = self.generation.wrapping_add(1);
        self.loading = false;
        self.pending_selection = None;
        if let Some(focus) = self.previous_focus.take() {
            client_ui_kit::gpui_compat::focus(window, &focus, cx);
        }
        cx.notify();
    }
    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open {
            self.dismiss(window, cx);
            return;
        }
        self.open = true;
        self.local_open = true;
        self.remote_open = true;
        self.expanded_groups.clear();
        self.previous_focus = window.focused(cx);
        self.error = None;
        self.context = self.git.read(cx).header_context();
        self.highlighted = self.context.as_ref().map(|context| context.2.clone());
        self.input
            .update(cx, |input, cx| input.set_text(String::new(), cx));
        self.reload(cx);
        client_ui_kit::gpui_compat::focus(window, &self.input.focus_handle(cx), cx);
        cx.notify();
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        let picker = cx.entity().downgrade();
        let result = self.git.update(cx, |git, cx| {
            git.load_header_branches(cx, move |result, cx| {
                let _ = picker.update(cx, |this, cx| {
                    if !this.open || generation != this.generation {
                        return;
                    }
                    this.loading = false;
                    match result.and_then(|output| parse_branches(&output)) {
                        Ok(branches) => this.branches = branches,
                        Err(error) => {
                            this.branches.clear();
                            this.error = Some(error);
                        }
                    }
                    cx.notify();
                });
            })
        });
        if let Err(error) = result {
            self.loading = false;
            self.error = Some(error);
        }
        cx.notify();
    }
    fn choose(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .context
            .as_ref()
            .is_some_and(|context| context.2 == name)
        {
            self.dismiss(window, cx);
            return;
        }
        if self.loading || !self.branches.iter().any(|branch| branch.name == name) {
            return;
        }
        self.pending_selection = Some(name.clone());
        self.error = None;
        self.git.update(cx, |git, cx| {
            git.execute_repository_action(
                "root".into(),
                GitAction::SwitchBranch { name },
                window,
                cx,
            )
        });
        cx.notify();
    }
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.dismiss(window, cx),
            "enter" => {
                if self.local_open && !self.loading
                    && let Some(name) = self.highlighted.clone()
                    && branch_rows(&self.branches, &self.query, &self.expanded_groups).iter().any(|row| matches!(row, BranchRow::Branch { branch, .. } if branch.name == name))
                {
                    self.choose(name, window, cx);
                }
            }
            "up" | "down" => {
                if !self.local_open {
                    return;
                }
                let names = branch_rows(&self.branches, &self.query, &self.expanded_groups)
                    .into_iter()
                    .filter_map(|row| match row {
                        BranchRow::Branch { branch, .. } => Some(branch.name),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    return;
                }
                let current = names
                    .iter()
                    .position(|name| Some(name) == self.highlighted.as_ref());
                let next = if event.keystroke.key == "up" {
                    current
                        .unwrap_or(0)
                        .checked_sub(1)
                        .unwrap_or(names.len() - 1)
                } else {
                    current.map_or(0, |index| (index + 1) % names.len())
                };
                self.highlighted = Some(names[next].clone());
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for BranchPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scope = PopupScope::default();
        let branch = self
            .context
            .as_ref()
            .map_or("ブランチ", |context| context.2.as_str());
        let trigger = header_button(
            "header-branch",
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(Icon::new(IconName::Git))
                .child(branch.to_owned())
                .child(Icon::new(IconName::ChevronDown).size(px(12.))),
            cx,
        )
        .debug_selector(|| "branch-menu-trigger".into())
        .when(self.open, |button| {
            button.bg(theme::colors(cx).button_background_focused)
        })
        .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx)));
        div().on_key_down(cx.listener(Self::key_down)).child(
            Popup::new(trigger, PopupPlacement::BelowStart, scope)
                .on_dismiss(cx.listener(|this, _: &(), window, cx| this.dismiss(window, cx)))
                .when(self.open, |popup| popup.content(self.panel(window, cx))),
        )
    }
}
