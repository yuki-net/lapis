use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use ext_git_contract::{
    ChangeKind, ChangedFile, FileDiff, GitBackend, GitError, GitErrorKind, RepositoryStatus,
    TaskWorktree, WorktreeState,
};

use crate::support::{
    git_bytes, git_bytes_allow_exit_code, git_common_directory, git_repository_gate, git_text,
    stable_path_hash,
};
use crate::{atomic, git_watch};

#[derive(Clone)]
pub struct LocalGitBackend {
    state_root: PathBuf,
    worktree_root: PathBuf,
}

impl LocalGitBackend {
    pub fn new(state_root: PathBuf, worktree_root: PathBuf) -> Self {
        Self {
            state_root,
            worktree_root,
        }
    }

    pub fn user_default() -> Self {
        let base = env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir)
            .join(protocol_types::app_identity::HOST.data_directory_name());
        Self::new(base.join("git-v1"), base.join("worktrees"))
    }

    fn record_path(&self, task_id: &protocol_types::editor_core::TaskId) -> PathBuf {
        self.state_root
            .join(format!("worktree-{}.json", task_id.as_str()))
    }

    fn save_worktree(&self, worktree: &TaskWorktree) -> Result<(), GitError> {
        atomic::atomic_json_write(&self.record_path(&worktree.task_id), worktree)
            .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))
    }
}

impl GitBackend for LocalGitBackend {
    fn watch_repository(
        &self,
        repository: &Path,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn ext_git_contract::GitWatch>, GitError> {
        Ok(Box::new(git_watch::LocalGitWatch::new(repository, notify)?))
    }
    fn discover_repositories(&self, workspace: &Path) -> Result<Vec<PathBuf>, GitError> {
        let root = fs::canonicalize(workspace)
            .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
        let mut candidates = vec![root.clone()];
        for entry in fs::read_dir(&root)
            .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?
        {
            let entry =
                entry.map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            if entry
                .file_type()
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?
                .is_dir()
            {
                candidates.push(entry.path());
            }
        }
        let mut repositories = Vec::new();
        for candidate in candidates {
            match fs::metadata(candidate.join(".git")) {
                Ok(metadata) if metadata.is_dir() || metadata.is_file() => {}
                Ok(_) => continue,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(GitError::new(GitErrorKind::Io, error.to_string())),
            };
            let actual = match git_text(&candidate, &["rev-parse", "--show-toplevel"]) {
                Ok(actual) => actual,
                Err(error) if error.kind() == GitErrorKind::NotRepository => continue,
                Err(error) => return Err(error),
            };
            let actual = fs::canonicalize(actual.trim())
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            if actual
                == fs::canonicalize(&candidate)
                    .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?
                && actual.starts_with(&root)
            {
                repositories.push(actual);
            }
        }
        repositories.sort();
        repositories.dedup();
        Ok(repositories)
    }
    fn execute(
        &self,
        repository: &Path,
        request: ext_git_contract::GitActionRequest,
    ) -> Result<ext_git_contract::GitActionResult, GitError> {
        let gate = git_repository_gate(repository)?;
        let _guard = gate
            .lock()
            .map_err(|_| GitError::new(GitErrorKind::Io, "Repositoryの操作lockが利用できません"))?;
        self.execute_action(repository, request)
    }
    fn status(&self, repository: &Path) -> Result<RepositoryStatus, GitError> {
        let root = git_text(repository, &["rev-parse", "--show-toplevel"])?;
        let head = git_text(repository, &["rev-parse", "--verify", "HEAD"]).unwrap_or_default();
        let output = git_bytes(
            repository,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--branch",
                "--untracked-files=all",
            ],
        )?;
        let fields = output
            .split(|byte| *byte == 0)
            .filter(|field| !field.is_empty())
            .collect::<Vec<_>>();
        let mut branch = "HEAD".to_owned();
        let mut files = Vec::new();
        let mut index = 0;
        while index < fields.len() {
            let field = fields[index];
            let text = String::from_utf8_lossy(field);
            if let Some(value) = text.strip_prefix("## ") {
                branch = value.split("...").next().unwrap_or(value).to_owned();
                index += 1;
                continue;
            }
            if field.len() < 4 {
                return Err(GitError::new(
                    GitErrorKind::InvalidOutput,
                    "Git status の形式が不正です",
                ));
            }
            let x = char::from(field[0]);
            let y = char::from(field[1]);
            let path = PathBuf::from(String::from_utf8_lossy(&field[3..]).into_owned());
            let renamed_or_copied = matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C');
            let old_path = if renamed_or_copied {
                index += 1;
                fields
                    .get(index)
                    .map(|old| PathBuf::from(String::from_utf8_lossy(old).into_owned()))
            } else {
                None
            };
            if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
                files.push(ChangedFile {
                    path,
                    old_path,
                    kind: ChangeKind::Conflicted,
                    staged: false,
                });
            } else if x == '?' && y == '?' {
                files.push(ChangedFile {
                    path,
                    old_path,
                    kind: ChangeKind::Untracked,
                    staged: false,
                });
            } else {
                for (change, staged) in [(x, true), (y, false)] {
                    if change == ' ' {
                        continue;
                    }
                    let kind = match change {
                        'A' => ChangeKind::Added,
                        'D' => ChangeKind::Deleted,
                        'R' | 'C' => ChangeKind::Renamed,
                        _ => ChangeKind::Modified,
                    };
                    files.push(ChangedFile {
                        path: path.clone(),
                        old_path: old_path.clone(),
                        kind,
                        staged,
                    });
                }
            }
            index += 1;
        }
        Ok(RepositoryStatus {
            root: PathBuf::from(root.trim()),
            branch: git_text(repository, &["symbolic-ref", "--quiet", "--short", "HEAD"])
                .map(|name| name.trim().to_owned())
                .unwrap_or(branch),
            head: head.trim().to_owned(),
            files,
        })
    }

    fn diff(&self, repository: &Path, path: &Path) -> Result<FileDiff, GitError> {
        let path_text = path.to_string_lossy();
        let untracked = self
            .status(repository)?
            .files
            .iter()
            .any(|file| file.path == path && file.kind == ChangeKind::Untracked);
        let output = if untracked {
            git_bytes_allow_exit_code(
                repository,
                &[
                    "diff",
                    "--no-index",
                    "--no-ext-diff",
                    "--no-color",
                    "--",
                    "/dev/null",
                    &path_text,
                ],
                1,
            )?
        } else {
            git_bytes(
                repository,
                &[
                    "diff",
                    "HEAD",
                    "--no-ext-diff",
                    "--no-color",
                    "--",
                    &path_text,
                ],
            )?
        };
        let patch = String::from_utf8_lossy(&output).into_owned();
        let additions = patch
            .lines()
            .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
            .count();
        let deletions = patch
            .lines()
            .filter(|line| line.starts_with('-') && !line.starts_with("---"))
            .count();
        Ok(FileDiff {
            path: path.to_owned(),
            additions,
            deletions,
            binary: patch.contains("Binary files"),
            patch,
        })
    }

    fn create_worktree(
        &self,
        repository: &Path,
        task_id: &protocol_types::editor_core::TaskId,
    ) -> Result<TaskWorktree, GitError> {
        let status = self.status(repository)?;
        let repository_key = format!("{:016x}", stable_path_hash(&status.root));
        let path = self
            .worktree_root
            .join(repository_key)
            .join(task_id.as_str());
        if path.exists() {
            return Err(GitError::new(
                GitErrorKind::Conflict,
                format!("Task worktree が既に存在します: {}", path.display()),
            ));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
        }
        let path_text = path.to_string_lossy();
        git_bytes(
            &status.root,
            &["worktree", "add", "--detach", &path_text, &status.head],
        )?;
        let record = TaskWorktree {
            task_id: task_id.clone(),
            repository_root: status.root,
            path,
            base_commit: status.head,
            state: WorktreeState::Active,
            conflict: None,
        };
        self.save_worktree(&record)?;
        Ok(record)
    }

    fn worktrees(&self, repository: &Path) -> Result<Vec<TaskWorktree>, GitError> {
        let canonical = self.status(repository)?.root;
        let common = git_common_directory(repository)?;
        let entries = match fs::read_dir(&self.state_root) {
            Ok(entries) => Some(entries),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(GitError::new(GitErrorKind::Io, error.to_string())),
        };
        let mut records = Vec::new();
        for entry in entries.into_iter().flatten() {
            let entry =
                entry.map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            if !entry.file_name().to_string_lossy().starts_with("worktree-") {
                continue;
            }
            let record: TaskWorktree = serde_json::from_slice(
                &fs::read(entry.path())
                    .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?,
            )
            .map_err(|error| GitError::new(GitErrorKind::InvalidOutput, error.to_string()))?;
            records.push(record);
        }
        let listing = git_bytes(repository, &["worktree", "list", "--porcelain", "-z"])?;
        let mut discovered = Vec::new();
        let mut path = None;
        let mut head = String::new();
        for field in listing.split(|byte| *byte == 0) {
            if let Some(value) = field.strip_prefix(b"worktree ") {
                path = Some(PathBuf::from(std::str::from_utf8(value).map_err(
                    |error| GitError::new(GitErrorKind::InvalidOutput, error.to_string()),
                )?));
            } else if let Some(value) = field.strip_prefix(b"HEAD ") {
                head = String::from_utf8_lossy(value).into_owned();
            } else if field.is_empty()
                && let Some(path) = path.take()
                && let Ok(path) = path.canonicalize()
                && path
                    != canonical
                        .canonicalize()
                        .unwrap_or_else(|_| canonical.clone())
            {
                if git_common_directory(&path).ok().as_ref() != Some(&common) {
                    continue;
                }
                let mut record = records
                    .iter()
                    .find(|record| {
                        record.state != WorktreeState::Discarded
                            && record.path.canonicalize().ok().as_ref() == Some(&path)
                    })
                    .cloned()
                    .unwrap_or_else(|| TaskWorktree {
                        task_id: protocol_types::editor_core::TaskId::new(format!(
                            "external-{:016x}",
                            stable_path_hash(&path)
                        )),
                        repository_root: canonical.clone(),
                        path: path.clone(),
                        base_commit: head.clone(),
                        state: WorktreeState::Active,
                        conflict: None,
                    });
                // 一覧の正本はGit。保存済みrecordから他Repositoryのpathを認可しない。
                record.repository_root = canonical.clone();
                record.path = path;
                discovered.push(record);
            }
        }
        discovered.sort_by(|left, right| left.task_id.as_str().cmp(right.task_id.as_str()));
        Ok(discovered)
    }

    fn import_file(&self, worktree: &TaskWorktree, path: &Path) -> Result<TaskWorktree, GitError> {
        if path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, std::path::Component::ParentDir))
        {
            return Err(GitError::new(
                GitErrorKind::Conflict,
                "取込 path が Workspace 外です",
            ));
        }
        let path_text = path.to_string_lossy();
        let shared_status = git_bytes(
            &worktree.repository_root,
            &["status", "--porcelain=v1", "-z", "--", &path_text],
        )?;
        if !shared_status.is_empty() {
            let mut conflicted = worktree.clone();
            conflicted.state = WorktreeState::Conflict;
            conflicted.conflict = Some(format!(
                "共有Workspaceにも変更があります: {}",
                path.display()
            ));
            self.save_worktree(&conflicted)?;
            return Err(GitError::new(
                GitErrorKind::Conflict,
                conflicted.conflict.clone().unwrap_or_default(),
            ));
        }
        let source = worktree.path.join(path);
        let destination = worktree.repository_root.join(path);
        if source.is_file() {
            let bytes = fs::read(&source)
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            let parent = destination.parent().unwrap_or_else(|| Path::new("."));
            fs::create_dir_all(parent)
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            let mut temporary = tempfile::NamedTempFile::new_in(parent)
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            temporary
                .write_all(&bytes)
                .and_then(|()| temporary.as_file().sync_all())
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
            temporary
                .persist(&destination)
                .map_err(|error| GitError::new(GitErrorKind::Io, error.error.to_string()))?;
        } else if destination.exists() {
            fs::remove_file(&destination)
                .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
        }
        let mut integrated = worktree.clone();
        integrated.state = WorktreeState::Integrated;
        integrated.conflict = None;
        self.save_worktree(&integrated)?;
        Ok(integrated)
    }

    fn discard_worktree(&self, worktree: &TaskWorktree) -> Result<TaskWorktree, GitError> {
        if !self.status(&worktree.path)?.files.is_empty() {
            return Err(GitError::new(
                GitErrorKind::Conflict,
                "未保存・未Commitの変更があるWorktreeは削除できません",
            ));
        }
        if git_text(
            &worktree.path,
            &["branch", "--contains", "HEAD", "--format=%(refname)"],
        )?
        .trim()
        .is_empty()
        {
            return Err(GitError::new(
                GitErrorKind::Conflict,
                "WorktreeのCommitを先にBranchへ保存してください",
            ));
        }
        let path_text = worktree.path.to_string_lossy();
        git_bytes(
            &worktree.repository_root,
            &["worktree", "remove", "--", &path_text],
        )?;
        let mut discarded = worktree.clone();
        discarded.state = WorktreeState::Discarded;
        discarded.conflict = None;
        self.save_worktree(&discarded)?;
        Ok(discarded)
    }
}
