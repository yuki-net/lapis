use crate::components::action_button;
use client_state::{ConversationRecord, Project, SourceRole};
use client_ui_kit::theme;
use gpui::{Context, Render, Window, div, prelude::*};
use protocol_types::editor_core::{ConversationId, ProjectId};
use std::path::PathBuf;

#[derive(Clone)]
pub(crate) enum ConversationEvent {
    RegisterProject,
    RegisterSource(ProjectId),
    Create {
        project: ProjectId,
        primary: PathBuf,
        sub: Option<PathBuf>,
    },
    Switch(ConversationId),
    Source(SourceRole),
}

pub(crate) struct ConversationFeature {
    pub(crate) records: Vec<ConversationRecord>,
    pub(crate) active: Option<ConversationId>,
    pub(crate) context: Option<ConversationId>,
    projects: Vec<Project>,
    selected_project: Option<ProjectId>,
    primary: Option<PathBuf>,
    sub: Option<PathBuf>,
    error: Option<String>,
}
impl gpui::EventEmitter<ConversationEvent> for ConversationFeature {}
impl ConversationFeature {
    pub(crate) fn new() -> Self {
        Self {
            records: Vec::new(),
            active: None,
            context: None,
            projects: Vec::new(),
            selected_project: None,
            primary: None,
            sub: None,
            error: None,
        }
    }
    fn select_project(&mut self, id: ProjectId) {
        self.primary = self
            .projects
            .iter()
            .find(|project| project.id() == &id)
            .map(|project| project.root().to_owned());
        self.sub = None;
        self.selected_project = Some(id);
    }
    pub(crate) fn update(
        &mut self,
        records: Vec<ConversationRecord>,
        projects: Vec<Project>,
        error: Option<String>,
        active: ConversationId,
        cx: &mut Context<Self>,
    ) {
        let switched = self.active.as_ref() != Some(&active);
        self.records = records;
        self.projects = projects;
        self.error = error;
        if switched || self.selected_project.is_none() {
            let selected = self
                .records
                .iter()
                .find(|record| record.id == active)
                .and_then(|record| project_of(&self.projects, record))
                .map(|project| project.id().clone())
                .or_else(|| self.projects.first().map(|project| project.id().clone()));
            if let Some(selected) = selected
                && self.selected_project.as_ref() != Some(&selected)
            {
                self.select_project(selected);
            }
        }
        self.active = Some(active);
        cx.notify();
    }
}

/// 会話が所属するProject。現在のrootまたは退避中のrootがProjectのソースに含まれる。
fn project_of<'a>(projects: &'a [Project], record: &ConversationRecord) -> Option<&'a Project> {
    let current = record.workspace.root.as_deref();
    let parked = record
        .other_workspace
        .as_ref()
        .and_then(|workspace| workspace.root.as_deref());
    projects.iter().find(|project| {
        project
            .sources()
            .any(|source| Some(source.as_path()) == current || Some(source.as_path()) == parked)
    })
}
impl Render for ConversationFeature {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sources = self
            .projects
            .iter()
            .find(|project| Some(project.id()) == self.selected_project.as_ref())
            .map(|project| project.sources().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let mut view =
            div()
                .flex()
                .flex_col()
                .gap_2()
                .py_2()
                .child(action_button("Projectを登録…", false, cx).on_click(
                    cx.listener(|_, _, _, cx| cx.emit(ConversationEvent::RegisterProject)),
                ))
                .children(self.error.clone())
                .children(self.projects.iter().enumerate().map(|(index, project)| {
                    let id = project.id().clone();
                    div().id(("project-selector", index)).child(
                        action_button(
                            project.display_name().to_owned(),
                            Some(&id) == self.selected_project.as_ref(),
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_project(id.clone());
                            cx.notify();
                        })),
                    )
                }));
        if let Some(project) = self.selected_project.clone() {
            view = view.child(
                action_button("既存Repository / フォルダを追加…", false, cx).on_click(cx.listener(
                    move |_, _, _, cx| cx.emit(ConversationEvent::RegisterSource(project.clone())),
                )),
            );
        }
        view = view
            .child("新しい会話のソースを選択")
            .children(sources.iter().enumerate().map(|(index, source)| {
                let primary = source.clone();
                let sub = source.clone();
                div()
                    .id(("conversation-source", index))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(source.display().to_string())
                    .child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                action_button("Primary", self.primary.as_ref() == Some(source), cx)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.sub.as_ref() == Some(&primary) {
                                            this.sub = None;
                                        }
                                        this.primary = Some(primary.clone());
                                        cx.notify();
                                    })),
                            )
                            .when(self.primary.as_ref() != Some(source), |view| {
                                view.child(
                                    action_button(
                                        "Sub（任意）",
                                        self.sub.as_ref() == Some(source),
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.sub = if this.sub.as_ref() == Some(&sub) {
                                                None
                                            } else {
                                                Some(sub.clone())
                                            };
                                            cx.notify();
                                        },
                                    )),
                                )
                            }),
                    )
            }));
        if let (Some(project), Some(primary)) =
            (self.selected_project.clone(), self.primary.clone())
        {
            let sub = self.sub.clone();
            view = view.child(action_button("会話を作成", true, cx).on_click(cx.listener(
                move |_, _, _, cx| {
                    cx.emit(ConversationEvent::Create {
                        project: project.clone(),
                        primary: primary.clone(),
                        sub: sub.clone(),
                    });
                },
            )));
        }
        view = view.children(
            self.records
                .iter()
                .filter(|record| {
                    project_of(&self.projects, record)
                        .is_some_and(|project| Some(project.id()) == self.selected_project.as_ref())
                })
                .enumerate()
                .map(|(index, record)| {
                    let id = record.id.clone();
                    let active = self.active.as_ref() == Some(&id);
                    div()
                        .id(("project-conversation", index))
                        .p_2()
                        .bg(if active {
                            theme::colors(cx).button_background_selected
                        } else {
                            theme::colors(cx).background_tertiary
                        })
                        .child(record.title.clone())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ConversationEvent::Switch(id.clone()))
                        }))
                }),
        );
        view = view.children(
            self.records
                .iter()
                .filter(|record| {
                    project_of(&self.projects, record).is_none()
                        && !record.workspace.open_documents.is_empty()
                })
                .enumerate()
                .map(|(index, record)| {
                    let id = record.id.clone();
                    div()
                        .id(("scratch-draft", index))
                        .p_2()
                        .child("未所属の下書き（Project外）")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ConversationEvent::Switch(id.clone()))
                        }))
                }),
        );
        if let Some(record) = self
            .records
            .iter()
            .find(|record| Some(&record.id) == self.context.as_ref())
        {
            let primary = if record.source_role == SourceRole::Primary {
                record.workspace.root.clone()
            } else {
                record
                    .other_workspace
                    .as_ref()
                    .and_then(|workspace| workspace.root.clone())
            };
            let sub = record.sub_root.clone();
            view = view
                .child(format!(
                    "操作対象（Editor / Terminal / Git）: {}",
                    record.title
                ))
                .child(
                    action_button(
                        format!(
                            "Primary: {}",
                            primary
                                .as_ref()
                                .map(|root| root.display().to_string())
                                .unwrap_or_default()
                        ),
                        record.source_role == SourceRole::Primary,
                        cx,
                    )
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ConversationEvent::Source(SourceRole::Primary))
                    })),
                );
            if let Some(sub) = sub {
                view = view.child(
                    action_button(
                        format!("Sub: {}", sub.display()),
                        record.source_role == SourceRole::Sub,
                        cx,
                    )
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(ConversationEvent::Source(SourceRole::Sub))
                    })),
                );
            }
        }
        view
    }
}
