use std::path::Path;

use ext_git_contract::{
    ChangeKind, ConflictSide, GitAction, GitActionRequest, GitActionResult, GitBackend, GitError,
    GitErrorKind,
};

use crate::backend::LocalGitBackend;
use crate::support::git_text;

mod patch;
mod validate;

use patch::*;
use validate::*;

impl LocalGitBackend {
    pub(super) fn execute_action(
        &self,
        repository: &Path,
        request: GitActionRequest,
    ) -> Result<GitActionResult, GitError> {
        let status = self.status(repository)?;
        if request.action.is_mutation() && request.expected_head.as_deref() != Some(&status.head) {
            return Err(invalid(
                "HEADが表示時から変わりました。Statusを更新して操作し直してください",
            ));
        }
        let mutation = request.action.is_mutation();
        let action = request.action.clone();
        let text = match request.action {
            GitAction::Diff { path, staged } => diff(repository, &path, staged)?,
            GitAction::Stage { path } => git_text(repository, &["add", "--", relative(&path)?])?,
            GitAction::Unstage { path } => {
                let path = relative(&path)?;
                let mut paths = vec![path];
                if let Some(old) = status
                    .files
                    .iter()
                    .find(|file| file.path == Path::new(path) && file.staged)
                    .and_then(|file| file.old_path.as_ref())
                {
                    paths.push(
                        old.to_str()
                            .ok_or_else(|| invalid("Git pathを解釈できません"))?,
                    );
                }
                let mut args = if status.head.is_empty() {
                    vec!["rm", "--cached", "--"]
                } else {
                    vec!["restore", "--staged", "--"]
                };
                args.extend(paths);
                git_text(repository, &args)?
            }
            GitAction::Restore {
                path,
                expected_patch,
            } => {
                if expected_patch.is_empty()
                    || expected_patch.len() > 1024 * 1024
                    || diff(repository, &path, false)? != expected_patch
                {
                    return Err(invalid("Diff changed; refresh before restore"));
                }
                git_text(
                    repository,
                    &["restore", "--worktree", "--", relative(&path)?],
                )?
            }
            GitAction::StageHunk {
                path,
                staged,
                hunk,
                expected_patch,
            } => {
                if expected_patch.len() > 1024 * 1024 {
                    return Err(invalid("部分Stageのpatchが大きすぎます"));
                }
                let current = diff(repository, &path, staged)?;
                if current != expected_patch {
                    return Err(invalid(
                        "Diffが変更されました。更新してhunkを選び直してください",
                    ));
                }
                apply_patch(repository, selected_hunk(&current, hunk)?, staged)?;
                String::new()
            }
            GitAction::Commit { message } | GitAction::Amend { message } => {
                if message.trim().is_empty() || message.len() > 64 * 1024 || message.contains('\0')
                {
                    return Err(invalid("Commit messageを入力してください"));
                }
                let mut args = vec!["-c", "core.editor=true", "commit"];
                if matches!(action, GitAction::Amend { .. }) {
                    args.push("--amend");
                }
                args.extend(["-m", &message]);
                git_text(repository, &args)?
            }
            GitAction::History => {
                if status.head.is_empty() {
                    String::new()
                } else {
                    git_text(
                        repository,
                        &[
                            "log",
                            "-60",
                            "--date=iso-strict",
                            "--format=%h %ad %an%n%s%n",
                            "--no-decorate",
                        ],
                    )?
                }
            }
            GitAction::Branches => git_text(
                repository,
                &[
                    "branch",
                    "--list",
                    "--format=%(HEAD) %(refname:short) %(objectname:short)",
                ],
            )?,
            GitAction::CreateBranch { name: branch } => {
                git_text(
                    repository,
                    &["check-ref-format", "--branch", name(&branch)?],
                )?;
                git_text(repository, &["branch", "--", &branch])?
            }
            GitAction::SwitchBranch { name: branch } => {
                git_text(repository, &["switch", "--", name(&branch)?])?
            }
            GitAction::DeleteBranch { name: branch } => {
                git_text(repository, &["branch", "-d", "--", name(&branch)?])?
            }
            GitAction::Fetch => git_text(
                repository,
                &[
                    "-c",
                    "credential.interactive=never",
                    "fetch",
                    "--all",
                    "--prune",
                ],
            )?,
            GitAction::Pull => git_text(
                repository,
                &[
                    "-c",
                    "credential.interactive=never",
                    "pull",
                    "--ff-only",
                    "--no-edit",
                ],
            )?,
            GitAction::Push => {
                if git_text(repository, &["rev-parse", "--verify", "@{upstream}"]).is_ok() {
                    git_text(repository, &["-c", "credential.interactive=never", "push"])?
                } else {
                    git_text(
                        repository,
                        &[
                            "-c",
                            "credential.interactive=never",
                            "push",
                            "--set-upstream",
                            "--",
                            "origin",
                            &format!("refs/heads/{}", status.branch),
                        ],
                    )?
                }
            }
            GitAction::Stashes => git_text(repository, &["stash", "list", "--format=%gd %H %gs"])?,
            GitAction::StashPush { message } => {
                if message.len() > 4096 || message.contains('\0') {
                    return Err(invalid("Stash messageが不正です"));
                }
                git_text(
                    repository,
                    &["stash", "push", "--include-untracked", "-m", &message],
                )?
            }
            GitAction::StashApply {
                index,
                expected_oid,
            } => stash(repository, "apply", index, &expected_oid)?,
            GitAction::StashPop {
                index,
                expected_oid,
            } => stash(repository, "pop", index, &expected_oid)?,
            GitAction::StashDrop {
                index,
                expected_oid,
            } => stash(repository, "drop", index, &expected_oid)?,
            GitAction::Merge { branch } => git_text(
                repository,
                &[
                    "-c",
                    "core.editor=true",
                    "merge",
                    "--no-edit",
                    "--",
                    name(&branch)?,
                ],
            )?,
            GitAction::AbortMerge => git_text(repository, &["merge", "--abort"])?,
            GitAction::Resolve { path, side } => {
                let path = relative(&path)?;
                if !status
                    .files
                    .iter()
                    .any(|file| file.path == Path::new(path) && file.kind == ChangeKind::Conflicted)
                {
                    return Err(invalid("競合中のファイルを選択してください"));
                }
                git_text(
                    repository,
                    &[
                        "checkout",
                        match side {
                            ConflictSide::Ours => "--ours",
                            ConflictSide::Theirs => "--theirs",
                        },
                        "--",
                        path,
                    ],
                )?
            }
        };
        let output = limit_git_output(mutation, text)?;
        let diff = match &action {
            GitAction::Diff { path, .. } => Some(ext_git_contract::GitDiffSnapshot {
                path: path.clone(),
                additions: output
                    .lines()
                    .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
                    .count(),
                deletions: output
                    .lines()
                    .filter(|line| line.starts_with('-') && !line.starts_with("---"))
                    .count(),
                binary: output
                    .lines()
                    .any(|line| line == "GIT binary patch" || line.starts_with("Binary files ")),
                patch: output.clone(),
            }),
            _ => None,
        };
        let stashes = if matches!(action, GitAction::Stashes) {
            output
                .lines()
                .map(|line| {
                    let mut fields = line.splitn(3, ' ');
                    let index = fields
                        .next()
                        .and_then(|v| v.strip_prefix("stash@{"))
                        .and_then(|v| v.strip_suffix('}'))
                        .and_then(|v| v.parse().ok());
                    match (index, fields.next(), fields.next()) {
                        (Some(index), Some(oid), Some(subject)) if !oid.is_empty() => {
                            Ok(ext_git_contract::GitStash {
                                index,
                                oid: oid.to_owned(),
                                subject: subject.to_owned(),
                            })
                        }
                        _ => Err(GitError::new(
                            GitErrorKind::InvalidOutput,
                            "Stash一覧の形式が不正です",
                        )),
                    }
                })
                .collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        Ok(GitActionResult {
            output,
            diff,
            stashes,
        })
    }
}

#[cfg(test)]
mod tests;
