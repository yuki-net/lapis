use client_ui_kit::components::{IconName, Menu, MenuEntry, MenuItemSpec, TreeItem};
use client_ui_kit::theme;
use gpui::{Context, Window, div, prelude::*, px};

use super::BranchPicker;
use super::model::{BranchRow, branch_rows};

impl BranchPicker {
    pub(super) fn spec(
        id: impl Into<gpui::SharedString>,
        label: impl Into<gpui::SharedString>,
        icon: IconName,
    ) -> MenuItemSpec {
        MenuItemSpec {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            icon: Some(icon),
            enabled: true,
            selected: false,
            indent: 0,
            tree: None,
            submenu: false,
            separator_before: false,
        }
    }
    pub(super) fn panel(&self, window: &Window, cx: &mut Context<Self>) -> Menu {
        let mut entries = Vec::new();
        let mut create = Self::spec("branch-create", "新規ブランチ…", IconName::FilePlus);
        create.enabled = self.context.is_some() && !self.loading;
        let create_enabled = create.enabled;
        entries.push(MenuEntry::new(create, cx, |row| {
            row.when(create_enabled, |row| {
                row.on_click(cx.listener(|this, _, window, cx| {
                    this.dismiss(window, cx);
                    this.git.update(cx, |git, cx| git.header_create_branch(cx));
                }))
            })
            .into_any_element()
        }));
        let mut section = Self::spec(
            "branch-local",
            "ローカル",
            if self.local_open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            },
        );
        section.separator_before = true;
        entries.push(MenuEntry::new(section, cx, |row| {
            row.debug_selector(|| "branch-local-section".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.local_open = !this.local_open;
                    cx.notify();
                }))
                .into_any_element()
        }));
        let rows = if self.local_open && !self.loading {
            branch_rows(&self.branches, &self.query, &self.expanded_groups)
        } else {
            Vec::new()
        };
        if self.local_open && (self.loading || rows.is_empty()) {
            let mut status = Self::spec(
                "branch-status",
                if self.loading {
                    "読み込み中…"
                } else if self.error.is_some() {
                    "ブランチを取得できません"
                } else {
                    "一致するブランチがありません"
                },
                IconName::Search,
            );
            status.enabled = false;
            entries.push(MenuEntry::new(status, cx, |row| row.into_any_element()));
        }
        for row in rows {
            match row {
                BranchRow::Group {
                    path,
                    label,
                    depth,
                    expanded,
                } => {
                    let mut spec =
                        Self::spec(format!("branch-group-{path}"), label, IconName::Files);
                    spec.tree = Some(TreeItem::Group { expanded });
                    spec.indent = depth + 1;
                    entries.push(MenuEntry::new(spec, cx, |row| {
                        row.on_click(cx.listener(move |this, _, _, cx| {
                            if !this.expanded_groups.insert(path.clone()) {
                                this.expanded_groups.remove(&path);
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                    }));
                }
                BranchRow::Branch {
                    branch,
                    label,
                    depth,
                } => {
                    let name = branch.name;
                    let current = self
                        .context
                        .as_ref()
                        .is_some_and(|context| context.2 == name);
                    let mut spec = Self::spec(
                        format!("branch-{name}"),
                        label,
                        if current {
                            IconName::BranchCurrent
                        } else {
                            IconName::Git
                        },
                    );
                    spec.indent = depth + 1;
                    spec.tree = Some(TreeItem::Leaf);
                    spec.enabled = !self.loading;
                    spec.selected = self.highlighted.as_ref().map_or_else(
                        || {
                            self.context
                                .as_ref()
                                .is_some_and(|context| context.2 == name)
                        },
                        |selected| selected == &name,
                    );
                    spec.shortcut = Some(
                        if self
                            .context
                            .as_ref()
                            .is_some_and(|context| context.2 == name)
                        {
                            format!("現在 · {}", branch.oid)
                        } else {
                            branch.oid
                        }
                        .into(),
                    );
                    let hover_name = name.clone();
                    entries.push(MenuEntry::new(spec, cx, |row| {
                        row.on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if *hovered && this.highlighted.as_ref() != Some(&hover_name) {
                                this.highlighted = Some(hover_name.clone());
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.choose(name.clone(), window, cx)
                        }))
                        .into_any_element()
                    }));
                }
            }
        }
        let mut remote = Self::spec(
            "branch-remote",
            "リモート",
            if self.remote_open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            },
        );
        remote.separator_before = true;
        entries.push(MenuEntry::new(remote, cx, |row| {
            row.debug_selector(|| "branch-remote-section".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.remote_open = !this.remote_open;
                    cx.notify();
                }))
                .into_any_element()
        }));
        if self.remote_open {
            let mut unavailable = Self::spec(
                "branch-remote-unavailable",
                "リモートブランチ一覧は未対応です",
                IconName::Git,
            );
            unavailable.enabled = false;
            unavailable.indent = 1;
            entries.push(MenuEntry::new(unavailable, cx, |row| {
                row.into_any_element()
            }));
        }
        if let Some(error) = &self.error {
            let mut spec = Self::spec("branch-error", error.clone(), IconName::Problems);
            spec.enabled = false;
            spec.separator_before = true;
            entries.push(MenuEntry::new(spec, cx, |row| {
                row.text_color(theme::colors(cx).danger_text)
                    .into_any_element()
            }));
        }
        Menu::new("branch-menu", entries)
            .debug_selector("branch-menu-panel")
            .header(div().m_2().child(self.input.clone()))
            .min_width(px(320.))
            .max_height_in_viewport(window)
    }
}
