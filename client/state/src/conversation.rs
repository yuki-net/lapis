use super::*;
use crate::WorktreeEnvironments;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use terminal_state::RestoredTerminal;
use types::editor_core::{ConversationId, ProjectId, TaskId, WorkspaceId};
use types::terminal::TerminalSnapshot;
use types::workspace::WorkspaceError;

fn new_conversation_id() -> Result<ConversationId, WorkspaceError> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| WorkspaceError::new("Conversation IDを生成できません"))?;
    let mut value = String::with_capacity(45);
    value.push_str("conversation-");
    for byte in bytes {
        use std::fmt::Write;
        write!(&mut value, "{byte:02x}").expect("Stringへの書き込み");
    }
    Ok(ConversationId::new(value))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConversationRecord {
    pub id: ConversationId,
    pub title: String,
    pub workspace: WorkspaceViewState,
    pub view: ConversationViewState,
    pub terminals: Vec<RestoredTerminal>,
    /// Subとして選んだ別ソースのroot。Primaryは`workspace.root`が現在の作業環境を表す。
    #[serde(default)]
    pub sub_root: Option<PathBuf>,
    /// 現在開いているGit Worktree。未設定ならソースrootで作業中。
    #[serde(default)]
    pub active_worktree: Option<WorktreeSelection>,
    #[serde(default)]
    pub source_role: SourceRole,
    #[serde(default)]
    pub other_workspace: Option<WorkspaceViewState>,
    #[serde(default)]
    pub other_terminals: Vec<RestoredTerminal>,
    #[serde(default)]
    pub parked_sources: Vec<ParkedSource>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParkedSource {
    pub workspace: WorkspaceViewState,
    pub terminals: Vec<RestoredTerminal>,
}

/// 現在の作業環境が指すGit Worktreeと、それを選んだソースのrole。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeSelection {
    pub role: SourceRole,
    pub id: TaskId,
}

impl ConversationRecord {
    /// 現在の作業環境のroot。Worktreeへ切り替え中ならそのrootを返す。
    fn active_root(&self) -> Option<&Path> {
        self.workspace.root.as_deref()
    }

    /// 指定したroleのソースroot。未切替ならsub_root、切替済みなら退避中のother_workspaceを使う。
    fn role_root(&self, role: SourceRole) -> Option<&Path> {
        if self.source_role == role {
            self.active_root()
        } else {
            self.other_workspace
                .as_ref()
                .and_then(|workspace| workspace.root.as_deref())
                .or(self.sub_root.as_deref())
        }
    }

    /// この記録が所属するProject。現在のrootまたは退避中のrootがProjectのソースに含まれる。
    fn project<'a>(&self, projects: &'a [Project]) -> Option<&'a Project> {
        projects.iter().find(|project| {
            let current = self.active_root();
            let parked = self
                .other_workspace
                .as_ref()
                .and_then(|workspace| workspace.root.as_deref());
            project
                .sources()
                .any(|source| Some(source.as_path()) == current || Some(source.as_path()) == parked)
        })
    }
}

pub type ConversationState = (
    Vec<Project>,
    Vec<ConversationRecord>,
    Option<ConversationId>,
);

pub trait ConversationRepository: Send + Sync {
    fn load(&self) -> Result<ConversationState, WorkspaceError>;
    fn save(
        &self,
        expected: &ConversationState,
        projects: &[Project],
        records: &[ConversationRecord],
        active: &ConversationId,
    ) -> Result<(), WorkspaceError>;

    /// Workbenchの表示変更を、ローカル保存を待たずに共有先へ通知する。
    /// 共有先を持たないRepositoryは何もしない。
    fn publish_workbench(
        &self,
        _view: &ConversationViewState,
        _workspace: &WorkspaceViewState,
    ) -> Result<(), WorkspaceError> {
        Ok(())
    }

    /// 競合中のWorkbenchをHostの状態で置き換え、UIへ適用するレイアウトを返す。
    /// 競合を扱わないRepositoryはNoneを返す。
    fn accept_workbench_remote(&self) -> Result<Option<ConversationViewState>, WorkspaceError> {
        Ok(None)
    }

    /// 競合中のローカル変更を最新のHost revisionで再送する。
    /// 競合を扱わないRepositoryは何もしない。
    fn retry_workbench_local(&self) -> Result<(), WorkspaceError> {
        Ok(())
    }

    /// 現在の Workspace を切り替える。共有を持たない実装は no-op。 */
    fn set_workspace(&self, _workspace: Option<&WorkspaceId>) {}
}

#[derive(Clone)]
pub struct ConversationSession {
    repository: Arc<dyn ConversationRepository>,
    records: Vec<ConversationRecord>,
    active: ConversationId,
    next_id: u64,
    projects: Vec<Project>,
    load_error: Option<String>,
    persisted: ConversationState,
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
    fn save(&mut self, editor: &mut EditorSession) -> Result<(), WorkspaceError> {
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

    fn validate_source(editor: &EditorSession, root: &Path) -> Result<WorkspaceId, WorkspaceError> {
        let id = editor
            .document_connection
            .workspace(root)
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        editor.repository.list_tree(root)?;
        Ok(id)
    }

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

    fn transaction<T>(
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

    pub fn discard_worktree(
        &mut self,
        editor: &mut EditorSession,
        environments: &dyn WorktreeEnvironments,
        id: &TaskId,
    ) -> Result<(), WorkspaceError> {
        let workspace = editor
            .workspace_id()
            .cloned()
            .ok_or_else(|| WorkspaceError::new("Workspaceがありません"))?;
        let root = environments
            .open_worktree(&workspace, id)
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        // 別Windowが保存した会話と、まだ保存していない手元の状態の両方を保護する。
        let (_, saved_records, _) = self.repository.load()?;
        let in_use = |record: &ConversationRecord| {
            std::iter::once(&record.workspace)
                .chain(record.other_workspace.iter())
                .any(|workspace| {
                    workspace
                        .root
                        .as_ref()
                        .is_some_and(|path| path.starts_with(&root))
                })
                || record.parked_sources.iter().any(|source| {
                    source
                        .workspace
                        .root
                        .as_ref()
                        .is_some_and(|path| path.starts_with(&root))
                        && (source
                            .workspace
                            .open_documents
                            .iter()
                            .any(|document| document.draft_content.is_some())
                            || source.terminals.iter().any(|terminal| {
                                !matches!(
                                    terminal.status,
                                    types::terminal::TerminalStatus::Exited
                                        | types::terminal::TerminalStatus::Failed
                                )
                            }))
                })
        };
        for record in self.records.iter().chain(&saved_records) {
            if in_use(record) {
                return Err(WorkspaceError::new(format!(
                    "会話「{}」が作業状態を保持しています。Worktreeは削除できません",
                    record.title
                )));
            }
        }
        let mut previous = self.clone();
        let mut next = self.clone();
        // 保存を先に確定する。失敗した場合はGitの削除を開始しない。
        for record in &mut next.records {
            record.parked_sources.retain(|source| {
                !source
                    .workspace
                    .root
                    .as_ref()
                    .is_some_and(|path| path.starts_with(&root))
            });
        }
        next.save(editor)?;
        *self = next;
        if editor.workspace_id() != Some(&workspace)
            || self.records.iter().any(|record| {
                in_use(record)
                    || record.parked_sources.iter().any(|source| {
                        source
                            .workspace
                            .root
                            .as_ref()
                            .is_some_and(|path| path.starts_with(&root))
                    })
            })
        {
            return Err(WorkspaceError::new(
                "会話の保存状態が更新されました。Worktree削除をやり直してください",
            ));
        }
        if let Err(error) = environments.discard_worktree(&workspace, id) {
            previous.persisted = self.persisted.clone();
            let restored = previous.save(editor);
            *self = previous;
            return Err(WorkspaceError::new(match restored {
                Ok(()) => error.to_string(),
                Err(restore) => format!(
                    "{error}。退避状態は手元に保持していますが、保存の復旧に失敗しました: {restore}"
                ),
            }));
        }
        Ok(())
    }

    /// 現在の会話の作業環境をGit Worktreeへ切り替える。`None` は退避中のソースへ戻す。
    pub fn set_worktree(
        &mut self,
        editor: &mut EditorSession,
        environments: &dyn WorktreeEnvironments,
        worktree: Option<&TaskId>,
    ) -> Result<(), WorkspaceError> {
        let record = self
            .active_record()
            .ok_or_else(|| WorkspaceError::new("会話が見つかりません"))?;
        if record.active_root() != editor.workspace_root() {
            return Err(WorkspaceError::new("会話の操作対象が変わっています"));
        }
        if let Some(id) = worktree
            && record
                .active_worktree
                .as_ref()
                .is_some_and(|selected| selected.id == *id && selected.role == record.source_role)
        {
            return Ok(());
        }
        let workspace = editor
            .workspace_id()
            .cloned()
            .ok_or_else(|| WorkspaceError::new("Workspaceがありません"))?;
        let root = match worktree {
            Some(id) => environments
                .open_worktree(&workspace, id)
                .map_err(|error| WorkspaceError::new(error.to_string()))?,
            None => {
                // Worktreeからソースへ戻る場合は、退避している直前の状態を使う。
                match record.parked_sources.last() {
                    Some(source) => source
                        .workspace
                        .root
                        .clone()
                        .ok_or_else(|| WorkspaceError::new("会話の作業環境がありません"))?,
                    None => return Ok(()),
                }
            }
        };
        if editor.workspace_root() == Some(root.as_path()) {
            return Ok(());
        }
        if worktree.is_some() {
            // 他方のソースが同じ環境を指している場合は切り替えない。
            let other = match record.source_role {
                SourceRole::Primary => SourceRole::Sub,
                SourceRole::Sub => SourceRole::Primary,
            };
            if record.role_root(other) == Some(root.as_path()) {
                return Err(WorkspaceError::new(
                    "PrimaryとSubは同じ環境を選択できません",
                ));
            }
        }
        self.transaction(editor, move |session, editor| {
            let record = session
                .records
                .iter_mut()
                .find(|record| record.id == session.active)
                .unwrap();
            let next = record
                .parked_sources
                .iter()
                .position(|source| source.workspace.root.as_deref() == Some(root.as_path()))
                .map(|index| record.parked_sources.remove(index))
                .unwrap_or_else(|| ParkedSource {
                    workspace: WorkspaceViewState {
                        root: Some(root),
                        ..Default::default()
                    },
                    terminals: Vec::new(),
                });
            let previous = ParkedSource {
                workspace: editor.snapshot(),
                terminals: record.terminals.clone(),
            };
            editor.restore_snapshot(next.workspace)?;
            record.workspace = editor.snapshot();
            record.terminals = next.terminals;
            record.active_worktree = worktree.map(|id| WorktreeSelection {
                role: record.source_role,
                id: id.clone(),
            });
            record.parked_sources.push(previous);
            session.save(editor)
        })
    }

    pub fn switch_source(
        &mut self,
        editor: &mut EditorSession,
        role: SourceRole,
    ) -> Result<(), WorkspaceError> {
        self.transaction(editor, |session, editor| {
            let record = session
                .records
                .iter_mut()
                .find(|record| record.id == session.active)
                .ok_or_else(|| WorkspaceError::new("会話が見つかりません"))?;
            if record.source_role == role {
                return Ok(());
            }
            let root = record
                .role_root(role)
                .ok_or_else(|| WorkspaceError::new("この会話にはそのソースがありません"))?
                .to_owned();
            let next = record
                .other_workspace
                .take()
                .unwrap_or_else(|| WorkspaceViewState {
                    root: Some(root.clone()),
                    ..Default::default()
                });
            if next.root.as_deref() != Some(&root) {
                return Err(WorkspaceError::new("会話の復元先が一致しません"));
            }
            record.other_workspace = Some(editor.snapshot());
            editor.restore_snapshot(next)?;
            record.workspace = editor.snapshot();
            record.source_role = role;
            std::mem::swap(&mut record.terminals, &mut record.other_terminals);
            session.save(editor)
        })
    }
}
