use std::path::Path;
use std::sync::Arc;

use client_terminal_state::RestoredTerminal;
use protocol_types::editor_core::{ConversationId, ProjectId, WorkspaceId};
use protocol_types::terminal::TerminalSnapshot;
use protocol_types::workspace::WorkspaceError;

use crate::{ConversationViewState, EditorSession, Project, SourceRole, WorkspaceViewState};

use super::record::{
    ConversationRecord, ConversationRepository, ConversationState, new_conversation_id,
};

#[derive(Clone)]
pub struct ConversationSession {
    pub(super) repository: Arc<dyn ConversationRepository>,
    pub(super) records: Vec<ConversationRecord>,
    pub(super) active: ConversationId,
    pub(super) next_id: u64,
    pub(super) projects: Vec<Project>,
    pub(super) load_error: Option<String>,
    pub(super) persisted: ConversationState,
}

impl ConversationSession {
    pub fn new(repository: Arc<dyn ConversationRepository>, initial: WorkspaceViewState) -> Self {
        let loaded = repository.load();
        let mut load_error = loaded.as_ref().err().map(ToString::to_string);
        let persisted = loaded.as_ref().cloned().unwrap_or_default();
        let (mut projects, mut records, active) = loaded.unwrap_or_default();
        if records.is_empty() {
            let id = new_conversation_id().unwrap_or_else(|error| {
                load_error.get_or_insert_with(|| error.to_string());
                ConversationId::new("conversation-unavailable")
            });
            records.push(ConversationRecord {
                id,
                title: "Conversation 1".to_owned(),
                workspace: initial,
                view: ConversationViewState::default(),
                terminals: Vec::new(),
                sub_root: None,
                active_worktree: None,
                source_role: SourceRole::Primary,
                other_workspace: None,
                other_terminals: Vec::new(),
                parked_sources: Vec::new(),
            });
        }
        let active = active
            .filter(|id| records.iter().any(|record| &record.id == id))
            .unwrap_or_else(|| records[0].id.clone());
        // 既存の会話をrootごとのProjectへ移行し、draftとTerminalの参照を保持する。
        for record in &mut records {
            if let Some(root) = record.workspace.root.clone()
                && !projects.iter().any(|project| project.root() == root)
            {
                let mut number = projects.len() + 1;
                while projects
                    .iter()
                    .any(|project| project.id().as_str() == format!("project-{number}"))
                {
                    number += 1;
                }
                projects.push(Project::new(
                    ProjectId::new(format!("project-{number}")),
                    root,
                ));
            }
        }
        let invalid = projects.iter().enumerate().any(|(index, project)| {
            project.root().as_os_str().is_empty()
                || projects[..index]
                    .iter()
                    .any(|other| other.id() == project.id())
        }) || records.iter().enumerate().any(|(index, record)| {
            records[..index].iter().any(|other| other.id == record.id)
                || record
                    .parked_sources
                    .iter()
                    .enumerate()
                    .any(|(index, source)| {
                        source.workspace.root.is_none()
                            || source.workspace.root == record.workspace.root
                            || record
                                .other_workspace
                                .as_ref()
                                .is_some_and(|other| other.root == source.workspace.root)
                            || record.parked_sources[..index]
                                .iter()
                                .any(|other| other.workspace.root == source.workspace.root)
                    })
        });
        let load_error = load_error.or_else(|| {
            invalid.then(|| {
                "Project/Conversationの保存状態が不正です。元の保存ファイルを保持します".into()
            })
        });
        let mut next_id = records.len() as u64 + 1;
        while records
            .iter()
            .any(|record| record.id.as_str() == format!("conversation-{next_id}"))
        {
            next_id += 1;
        }
        Self {
            repository,
            records,
            active,
            next_id,
            projects,
            load_error,
            persisted,
        }
    }

    pub fn records(&self) -> &[ConversationRecord] {
        &self.records
    }
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }
    pub fn accept_workbench_remote(&self) -> Result<Option<ConversationViewState>, WorkspaceError> {
        self.repository.accept_workbench_remote()
    }
    pub fn retry_workbench_local(&self) -> Result<(), WorkspaceError> {
        self.repository.retry_workbench_local()
    }
    /// 開いた Workspace を Repository へ伝える。起動後に Workspace を開いた場合も
    /// Workbench 共有を開始する。 */
    pub fn set_workspace(&self, workspace: Option<&WorkspaceId>) {
        self.repository.set_workspace(workspace);
    }
    pub(super) fn save(&mut self, editor: &mut EditorSession) -> Result<(), WorkspaceError> {
        let mut restore = None;
        if let Some(error) = &self.load_error {
            return Err(WorkspaceError::new(error));
        }
        if let Err(error) =
            self.repository
                .save(&self.persisted, &self.projects, &self.records, &self.active)
        {
            let mut latest = Self::new(self.repository.clone(), Default::default());
            if latest.load_error.is_some() || latest.persisted == self.persisted {
                return Err(error);
            }
            let mut desired_active = self.active.clone();
            for project in &self.projects {
                let index = if let Some(index) = latest
                    .projects
                    .iter()
                    .position(|item| item.root() == project.root())
                {
                    index
                } else {
                    let mut number = latest.projects.len() + 1;
                    while latest
                        .projects
                        .iter()
                        .any(|item| item.id().as_str() == format!("project-{number}"))
                    {
                        number += 1;
                    }
                    latest.projects.push(Project::new(
                        ProjectId::new(format!("project-{number}")),
                        project.root().to_owned(),
                    ));
                    latest.projects.len() - 1
                };
                for source in project.sources() {
                    latest.projects[index].register_source(source.clone());
                }
            }
            for record in &self.records {
                let base = self.persisted.1.iter().find(|item| item.id == record.id);
                if base == Some(record) {
                    continue;
                }
                let mut local = record.clone();
                let index = latest.records.iter().position(|item| item.id == record.id);
                if index.is_some_and(|index| latest.records[index] == local) {
                    continue;
                }
                if index.is_some_and(|index| Some(&latest.records[index]) != base) {
                    // 同じ会話を両Windowが変更した場合は、どちらの下書きも上書きしない。
                    local.id = new_conversation_id()?;
                    if latest.records.iter().any(|item| item.id == local.id) {
                        return Err(WorkspaceError::new("Conversation IDが重複しました"));
                    }
                    local.title.push_str("（競合から復旧）");
                    if record.id == self.active {
                        desired_active = local.id.clone();
                    }
                    latest.records.push(local);
                } else if let Some(index) = index {
                    latest.records[index] = local;
                } else {
                    latest.records.push(local);
                }
            }
            // 他のClientが選択中の会話を削除した場合、存在しないIDを保存しない。
            // ローカルで変更した会話が復旧された場合は、そのIDを優先する。
            if latest
                .records
                .iter()
                .any(|record| record.id == desired_active)
            {
                latest.active = desired_active;
            }
            latest.repository.save(
                &latest.persisted,
                &latest.projects,
                &latest.records,
                &latest.active,
            )?;
            let before = self.active_record().map(|record| &record.workspace);
            let after = latest.active_record().map(|record| &record.workspace);
            if before != after {
                restore = after.cloned();
            }
            *self = latest;
        }
        self.persisted = (
            self.projects.clone(),
            self.records.clone(),
            Some(self.active.clone()),
        );
        if let Some(workspace) = restore {
            editor.restore_snapshot(workspace)?;
        }
        Ok(())
    }

    pub fn close_workspace(&mut self, editor: &mut EditorSession) -> Result<(), WorkspaceError> {
        self.transaction(editor, |session, editor| {
            editor.close_workspace()?;
            session.create(editor, Default::default())?;
            Ok(())
        })
    }
    pub fn active_id(&self) -> &ConversationId {
        &self.active
    }

    pub fn active_record(&self) -> Option<&ConversationRecord> {
        self.records.iter().find(|record| record.id == self.active)
    }

    pub fn active_view(&self) -> ConversationViewState {
        self.records
            .iter()
            .find(|record| record.id == self.active)
            .map(|record| record.view.clone())
            .unwrap_or_default()
    }

    /// Workbenchの表示変更をローカル保存と分離して通知する。
    /// 記録の永続化は呼ばず、次のdebounce保存が同じ値を改めて保存する。
    pub fn publish_workbench(
        &self,
        editor: &EditorSession,
        view: ConversationViewState,
    ) -> Result<(), WorkspaceError> {
        let workspace = editor.snapshot();
        if let Some(record) = self.active_record()
            && record.active_root() != workspace.root.as_deref()
        {
            return Err(WorkspaceError::new(
                "会話の操作対象が変わっています。Projectの会話を選び直してください",
            ));
        }
        self.repository.publish_workbench(&view, &workspace)
    }

    pub fn restore_active(
        &self,
        editor: &mut EditorSession,
    ) -> Result<ConversationViewState, WorkspaceError> {
        let record = self
            .records
            .iter()
            .find(|record| record.id == self.active)
            .ok_or_else(|| WorkspaceError::new("Conversation が見つかりません"))?;
        editor.restore_snapshot(record.workspace.clone())?;
        Ok(record.view.clone())
    }

    /// 開いた Project が最後に保存した Conversation と同じ場合だけ、その状態を復元する。
    /// アプリ起動直後に無条件で以前の Project を開かないための境界でもある。
    pub fn restore_matching_workspace(
        &self,
        editor: &mut EditorSession,
    ) -> Result<Option<ConversationViewState>, WorkspaceError> {
        let Some(current_root) = editor.workspace_root() else {
            return Ok(None);
        };
        let Some(record) = self.active_record() else {
            return Ok(None);
        };
        if record.workspace.root.as_deref() != Some(current_root) {
            return Ok(None);
        }
        editor.restore_snapshot(record.workspace.clone())?;
        Ok(Some(record.view.clone()))
    }

    pub fn capture(
        &mut self,
        editor: &mut EditorSession,
        view: ConversationViewState,
        terminals: &[TerminalSnapshot],
    ) -> Result<(), WorkspaceError> {
        self.capture_with_terminals(editor, view, Some(terminals))
    }

    /// 未確定のTerminal表示は空の確定状態として保存せず、既存Resource参照を維持します。
    pub fn capture_with_terminals(
        &mut self,
        editor: &mut EditorSession,
        view: ConversationViewState,
        terminals: Option<&[TerminalSnapshot]>,
    ) -> Result<(), WorkspaceError> {
        // 旧来の snapshot 入力は境界で軽量な保存用の値へ落とす。
        let terminals = terminals.map(|terminals| {
            terminals
                .iter()
                .map(|terminal| RestoredTerminal {
                    id: Some(terminal.id.clone()),
                    cwd: terminal.cwd.clone(),
                    status: terminal.status,
                    columns: terminal.screen.size.columns,
                    rows: terminal.screen.size.rows,
                })
                .collect::<Vec<_>>()
        });
        let owner = self.active.clone();
        self.capture_bound(editor, view, Some(&owner), terminals.as_deref())
    }

    /// 表示中Terminalの参照はEditorの会話へ移さず、実際の所有会話に保存します。
    pub fn capture_bound(
        &mut self,
        editor: &mut EditorSession,
        view: ConversationViewState,
        terminal_owner: Option<&ConversationId>,
        terminals: Option<&[RestoredTerminal]>,
    ) -> Result<(), WorkspaceError> {
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.id == self.active)
        {
            let workspace = editor.snapshot();
            if record.active_root() != workspace.root.as_deref() {
                return Err(WorkspaceError::new(
                    "会話の操作対象が変わっています。Projectの会話を選び直してください",
                ));
            }
            record.workspace = workspace;
            record.view = view;
        }
        if let Some(terminals) = terminals
            && let Some(record) = self
                .records
                .iter_mut()
                .find(|record| Some(&record.id) == terminal_owner)
        {
            // 画面全体を持たない保存用の値なので、そのまま複製する。
            record.terminals = terminals.to_vec();
        }
        self.save(editor)
    }

    pub fn create(
        &mut self,
        editor: &mut EditorSession,
        view: ConversationViewState,
    ) -> Result<ConversationId, WorkspaceError> {
        let previous = self.clone();
        let id = new_conversation_id()?;
        if self.records.iter().any(|record| record.id == id) {
            return Err(WorkspaceError::new("Conversation IDが重複しました"));
        }
        self.next_id += 1;
        self.records.push(ConversationRecord {
            id: id.clone(),
            title: format!("Conversation {}", self.records.len() + 1),
            workspace: editor.snapshot(),
            view,
            terminals: Vec::new(),
            sub_root: None,
            active_worktree: None,
            source_role: SourceRole::Primary,
            other_workspace: None,
            other_terminals: Vec::new(),
            parked_sources: Vec::new(),
        });
        self.active = id.clone();
        if let Err(error) = self.save(editor) {
            *self = previous;
            return Err(error);
        }
        Ok(self.active.clone())
    }

    pub fn switch(
        &mut self,
        id: &ConversationId,
        editor: &mut EditorSession,
    ) -> Result<ConversationViewState, WorkspaceError> {
        let record = self
            .records
            .iter()
            .find(|record| &record.id == id)
            .cloned()
            .ok_or_else(|| WorkspaceError::new("Conversation が見つかりません"))?;
        self.transaction(editor, |session, editor| {
            editor.restore_snapshot(record.workspace)?;
            session.active = id.clone();
            session.save(editor)?;
            Ok(record.view)
        })
    }

    pub fn repository(&self) -> Arc<dyn ConversationRepository> {
        self.repository.clone()
    }

    pub(super) fn validate_source(
        editor: &EditorSession,
        root: &Path,
    ) -> Result<WorkspaceId, WorkspaceError> {
        let id = editor
            .document_connection
            .workspace(root)
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        editor.repository.list_tree(root)?;
        Ok(id)
    }
}
