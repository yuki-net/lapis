//! 拡張プロセス内の状態。Workspace ごとの監視購読と、発行した status の revision 管理を持つ。
//!
//! すべての Host 呼び出し（event 発行・監視購読）は dispatch を処理する同じスレッドから
//! 行う必要があるため、監視スレッドを起こさず、dispatch 駆動でのみ発行する。

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use ext_git_adapter::LocalGitBackend;
use ext_git_contract::{
    GitBackend, GitRepositorySnapshot, GitRepositoryStatus, GitSnapshot, WorktreeSnapshot,
};
use serde_json::{Value, json};

use crate::host::Host;

/// broker 呼び出しの method 名（host/app/src/extension_events.rs と同じ）。
pub(crate) const PUBLISH_EVENT_METHOD: &str = "extension.event.v1.publish";
pub(crate) const WATCH_SUBSCRIBE_METHOD: &str = "workspace.watch.v1.subscribe";

/// git 拡張が発行する extension.event の topic（host/runtime の橋渡しが再配信する）。
pub(crate) const STATUS_CHANGED_TOPIC: &str = "git.status_changed";
pub(crate) const REPOSITORIES_CHANGED_TOPIC: &str = "git.repositories_changed";
pub(crate) const WORKTREES_CHANGED_TOPIC: &str = "git.worktrees_changed";

/// 1 つの Workspace の監視状態。
struct WorkspaceState {
    root: PathBuf,
    /// 監視購読済みか。購読は broker 呼び出しなので 1 回だけ行う。
    subscribed: bool,
    /// 最後に発行した repository 一覧。変化時だけ event を出す。
    repositories: Option<Vec<GitRepositorySnapshot>>,
    /// repository id ごとの最後に発行した status と revision。
    statuses: HashMap<String, (GitSnapshot, u64)>,
    next_revision: u64,
}

impl WorkspaceState {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            subscribed: false,
            repositories: None,
            statuses: HashMap::new(),
            next_revision: 1,
        }
    }
}

/// 拡張の実体。activate で作り、dispatch ごとに使い、deactivate で捨てる。
pub(crate) struct ExtensionState {
    host: Host,
    backend: LocalGitBackend,
    workspaces: HashMap<String, WorkspaceState>,
}

impl ExtensionState {
    pub(crate) fn new(host: Host) -> Self {
        Self {
            host,
            backend: LocalGitBackend::user_default(),
            workspaces: HashMap::new(),
        }
    }

    pub(crate) fn backend(&self) -> &LocalGitBackend {
        &self.backend
    }

    /// Workspace を初めて見るときに監視を購読する。失敗は読み取り操作の失敗にはしない。
    fn ensure_workspace(&mut self, workspace_id: &str, root: &Path) {
        let entry = self
            .workspaces
            .entry(workspace_id.to_owned())
            .or_insert_with(|| WorkspaceState::new(root.to_owned()));
        if !entry.subscribed {
            let _ = self.host.call(
                WATCH_SUBSCRIBE_METHOD,
                json!({ "workspace_id": workspace_id }),
            );
            entry.subscribed = true;
        }
    }

    /// workspace_id と root を受け取り、監視購読を確認する。
    pub(crate) fn watch_workspace(&mut self, workspace_id: &str, root: &Path) {
        self.ensure_workspace(workspace_id, root);
    }

    /// repository 一覧の変化を発行する。一覧が変わったときだけ event になるよう Host が判断するが、
    /// 拡張側でも同じ内容の連続発行を避ける。
    pub(crate) fn publish_repositories(
        &mut self,
        workspace_id: &str,
        repositories: Vec<GitRepositorySnapshot>,
    ) {
        let Some(entry) = self.workspaces.get_mut(workspace_id) else {
            return;
        };
        if entry.repositories.as_ref() == Some(&repositories) {
            return;
        }
        entry.repositories = Some(repositories.clone());
        let _ = self.host.call(
            PUBLISH_EVENT_METHOD,
            json!({
                "workspace_id": workspace_id,
                "topic": REPOSITORIES_CHANGED_TOPIC,
                "payload": { "repositories": repositories },
            }),
        );
    }

    /// status を発行する。内容が前回と同じなら revision を進めず、Host 側の重複排除に任せる。
    /// 発行に使った revision を返す（dispatch 応答にも同じ値を載せる）。
    pub(crate) fn publish_status(
        &mut self,
        workspace_id: &str,
        repository_id: String,
        status: GitSnapshot,
    ) -> u64 {
        let Some(entry) = self.workspaces.get_mut(workspace_id) else {
            return 0;
        };
        let revision = match entry.statuses.get(&repository_id) {
            Some((previous, revision)) if same_status(previous, &status) => *revision,
            _ => {
                let revision = entry.next_revision;
                entry.next_revision = entry.next_revision.saturating_add(1);
                revision
            }
        };
        let mut status = status;
        status.revision = revision;
        entry
            .statuses
            .insert(repository_id.clone(), (status.clone(), revision));
        let payload = GitRepositoryStatus {
            repository_id,
            status,
        };
        let _ = self.host.call(
            PUBLISH_EVENT_METHOD,
            json!({
                "workspace_id": workspace_id,
                "topic": STATUS_CHANGED_TOPIC,
                "payload": payload,
            }),
        );
        revision
    }

    /// worktree の変化を発行する。
    pub(crate) fn publish_worktree(&mut self, workspace_id: &str, worktree: WorktreeSnapshot) {
        let _ = self.host.call(
            PUBLISH_EVENT_METHOD,
            json!({
                "workspace_id": workspace_id,
                "topic": WORKTREES_CHANGED_TOPIC,
                "payload": { "worktree": worktree },
            }),
        );
    }

    /// Workspace root から repository id を作る。worktree は含まない。
    pub(crate) fn repository_id(root: &Path, directory: &Path) -> Result<String, String> {
        let root = root
            .canonicalize()
            .map_err(|_| "repository is outside the workspace".to_owned())?;
        let directory = directory
            .canonicalize()
            .map_err(|_| "repository is outside the workspace".to_owned())?;
        if directory == root {
            return Ok("root".to_owned());
        }
        let relative = directory
            .strip_prefix(&root)
            .map_err(|_| "repository is outside the workspace".to_owned())?;
        Ok(format!("path:{}", relative_path(relative)))
    }

    /// 監視通知（snowfairy.system.workspace_event）を受けて Workspace 全体を再計算する。
    pub(crate) fn refresh_workspace(&mut self, workspace_id: &str) -> Result<Value, String> {
        let Some(entry) = self.workspaces.get(workspace_id) else {
            return Ok(json!({}));
        };
        let root = entry.root.clone();
        self.watch_workspace(workspace_id, &root);
        let repositories = self
            .backend
            .discover_repositories(&root)
            .map_err(git_error)?;
        let list = repositories
            .iter()
            .map(|path| repository_snapshot(&root, path))
            .collect::<Result<Vec<_>, _>>()?;
        self.publish_repositories(workspace_id, list);
        for path in &repositories {
            if let Ok(status) = self.backend.status(path) {
                let id = Self::repository_id(&root, path)?;
                let snapshot = project_status(&status, workspace_id, None)?;
                self.publish_status(workspace_id, id, snapshot);
            }
        }
        Ok(json!({}))
    }
}

/// Workspace root からの相対 path を wire 形式（forward slash）にする。
pub(crate) fn relative_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// 拡張が返す file path が Workspace 相対であることを検証する。
///
/// git の出力は通常すでに相対だが、絶対 path・`..`・空要素は受け入れない。
pub(crate) fn require_relative_wire_path(path: &Path) -> Result<String, String> {
    if path.is_absolute() {
        return Err(error_json("invalid_output", "absolute path is not allowed"));
    }
    let text = relative_path(path);
    if text.is_empty()
        || text.starts_with('/')
        || text
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(error_json(
            "invalid_output",
            "path is outside the workspace",
        ));
    }
    Ok(text)
}

/// discover_repositories の結果を wire の repository 一覧へ写す。
pub(crate) fn repository_snapshot(
    root: &Path,
    directory: &Path,
) -> Result<GitRepositorySnapshot, String> {
    let id = ExtensionState::repository_id(root, directory)?;
    let path = if id == "root" {
        None
    } else {
        Some(id.strip_prefix("path:").unwrap_or_default().to_owned())
    };
    Ok(GitRepositorySnapshot { id, path })
}

/// RepositoryStatus を wire の GitSnapshot へ写す。file path は相対・forward slash に正規化する。
pub(crate) fn project_status(
    status: &ext_git_contract::RepositoryStatus,
    workspace_id: &str,
    worktree_id: Option<protocol_types::editor_core::TaskId>,
) -> Result<GitSnapshot, String> {
    let files = status
        .files
        .iter()
        .map(|file| {
            Ok(ext_git_contract::GitFileSnapshot {
                path: require_relative_wire_path(&file.path)?,
                old_path: file
                    .old_path
                    .as_deref()
                    .map(require_relative_wire_path)
                    .transpose()?,
                kind: file.kind,
                staged: file.staged,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(GitSnapshot {
        workspace_id: protocol_types::editor_core::WorkspaceId::new(workspace_id),
        worktree_id,
        revision: 0,
        branch: status.branch.clone(),
        head: status.head.clone(),
        files,
    })
}

fn same_status(left: &GitSnapshot, right: &GitSnapshot) -> bool {
    left.branch == right.branch
        && left.head == right.head
        && left.worktree_id == right.worktree_id
        && left.files == right.files
}

/// GitError を契約の kind 文字列へ写す。message は Host 内部の診断用で、client には漏れない。
pub(crate) fn git_error(error: ext_git_contract::GitError) -> String {
    let kind = match error.kind() {
        ext_git_contract::GitErrorKind::NotRepository => "not_repository",
        ext_git_contract::GitErrorKind::Conflict => "conflict",
        ext_git_contract::GitErrorKind::InvalidOutput => "invalid_output",
        ext_git_contract::GitErrorKind::Unavailable => "unavailable",
        ext_git_contract::GitErrorKind::Io => "io",
    };
    error_json(kind, error.to_string())
}

/// 契約の error payload を作る。Host は kind だけを固定文言へ写し、message は client へ出さない。
pub(crate) fn error_json(kind: &str, message: impl Into<String>) -> String {
    json!({ "kind": kind, "message": message.into() }).to_string()
}
