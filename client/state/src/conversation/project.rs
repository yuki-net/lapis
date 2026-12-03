use std::path::PathBuf;

use protocol_types::editor_core::{ConversationId, ProjectId};
use protocol_types::workspace::WorkspaceError;

use crate::{ConversationViewState, EditorSession, Project, SourceRole};

use super::ConversationRecord;
use super::record::new_conversation_id;
use super::session::ConversationSession;

impl ConversationSession {
    pub fn register_project(
        &mut self,
        editor: &mut EditorSession,
        root: PathBuf,
    ) -> Result<ProjectId, WorkspaceError> {
        let workspace = Self::validate_source(editor, &root)?;
        for project in &self.projects {
            if editor
                .document_connection
                .workspace(project.root())
                .ok()
                .as_ref()
                == Some(&workspace)
            {
                return Ok(project.id().clone());
            }
        }
        let mut number = self.projects.len() + 1;
        while self
            .projects
            .iter()
            .any(|project| project.id().as_str() == format!("project-{number}"))
        {
            number += 1;
        }
        let id = ProjectId::new(format!("project-{number}"));
        self.projects.push(Project::new(id.clone(), root.clone()));
        if let Err(error) = self.save(editor) {
            self.projects.pop();
            return Err(error);
        }
        Ok(self
            .projects
            .iter()
            .find(|project| project.root() == root)
            .expect("saved project")
            .id()
            .clone())
    }

    /// 既存の会話を再利用する。複数候補のときは明示的な会話選択を求める。
    pub fn open_project(
        &mut self,
        editor: &mut EditorSession,
        root: PathBuf,
    ) -> Result<(), WorkspaceError> {
        let project = self.register_project(editor, root.clone())?;
        let candidates: Vec<_> = self
            .records
            .iter()
            .filter(|record| {
                record
                    .project(&self.projects)
                    .is_some_and(|owned| owned.id() == &project)
            })
            .map(|record| record.id.clone())
            .collect();
        match candidates.as_slice() {
            [] => {
                self.create_conversation(editor, &project, root, None)?;
            }
            [id] => {
                self.switch(id, editor)?;
            }
            _ => {
                return Err(WorkspaceError::new(
                    "このProjectには複数の会話があります。左側のProject / Conversationから選択してください",
                ));
            }
        }
        Ok(())
    }

    pub fn register_source(
        &mut self,
        editor: &mut EditorSession,
        id: &ProjectId,
        root: PathBuf,
    ) -> Result<(), WorkspaceError> {
        let workspace = Self::validate_source(editor, &root)?;
        let project = self
            .projects
            .iter()
            .find(|project| project.id() == id)
            .ok_or_else(|| WorkspaceError::new("Projectが見つかりません"))?;
        if project.sources().any(|source| {
            editor.document_connection.workspace(source).ok().as_ref() == Some(&workspace)
        }) {
            return Ok(());
        }
        let previous = self.projects.clone();
        self.projects
            .iter_mut()
            .find(|project| project.id() == id)
            .unwrap()
            .register_source(root);
        if let Err(error) = self.save(editor) {
            self.projects = previous;
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn transaction<T>(
        &mut self,
        editor: &mut EditorSession,
        operation: impl FnOnce(&mut Self, &mut EditorSession) -> Result<T, WorkspaceError>,
    ) -> Result<T, WorkspaceError> {
        let previous = self.clone();
        let workspace = editor.snapshot();
        let result = operation(self, editor);
        if result.is_err() {
            *self = previous;
            if editor.snapshot() != workspace {
                editor.restore_snapshot(workspace)?;
            }
        }
        result
    }

    pub fn create_conversation(
        &mut self,
        editor: &mut EditorSession,
        project: &ProjectId,
        primary: PathBuf,
        sub: Option<PathBuf>,
    ) -> Result<ConversationId, WorkspaceError> {
        let project = self
            .projects
            .iter()
            .find(|candidate| candidate.id() == project)
            .ok_or_else(|| WorkspaceError::new("Projectが見つかりません"))?;
        if !project.sources().any(|source| source == &primary)
            || sub.as_ref().is_some_and(|sub| {
                sub == &primary || !project.sources().any(|source| source == sub)
            })
        {
            return Err(WorkspaceError::new(
                "Primary/SubはProjectに登録した異なる既存ソースから選択してください",
            ));
        }
        let primary_id = Self::validate_source(editor, &primary)?;
        if let Some(sub) = &sub
            && Self::validate_source(editor, sub)? == primary_id
        {
            return Err(WorkspaceError::new(
                "PrimaryとSubは同じ環境を選択できません",
            ));
        }
        self.transaction(editor, move |session, editor| {
            editor.open_workspace(primary)?;
            let id = new_conversation_id()?;
            if session.records.iter().any(|record| record.id == id) {
                return Err(WorkspaceError::new("Conversation IDが重複しました"));
            }
            session.next_id += 1;
            session.records.push(ConversationRecord {
                id: id.clone(),
                title: format!("Conversation {}", session.next_id - 1),
                workspace: editor.snapshot(),
                view: ConversationViewState::default(),
                terminals: Vec::new(),
                sub_root: sub,
                active_worktree: None,
                source_role: SourceRole::Primary,
                other_workspace: None,
                other_terminals: Vec::new(),
                parked_sources: Vec::new(),
            });
            session.active = id.clone();
            session.save(editor)?;
            Ok(session.active.clone())
        })
    }
}
