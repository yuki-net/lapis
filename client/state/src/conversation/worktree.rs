use protocol_types::editor_core::TaskId;
use protocol_types::workspace::WorkspaceError;

use crate::{EditorSession, SourceRole, WorkspaceViewState, WorktreeEnvironments};

use super::record::{ConversationRecord, ParkedSource, WorktreeSelection};
use super::session::ConversationSession;

impl ConversationSession {
    pub fn discard_worktree(
        &mut self,
        editor: &mut EditorSession,
        environments: Option<&dyn WorktreeEnvironments>,
        id: &TaskId,
    ) -> Result<(), WorkspaceError> {
        let environments = environments
            .ok_or_else(|| WorkspaceError::new("Worktree を提供する拡張がありません"))?;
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
                                    protocol_types::terminal::TerminalStatus::Exited
                                        | protocol_types::terminal::TerminalStatus::Failed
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
        environments: Option<&dyn WorktreeEnvironments>,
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
                .ok_or_else(|| WorkspaceError::new("Worktree を提供する拡張がありません"))?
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
