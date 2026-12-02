use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use git::{GitError, GitErrorKind};

use crate::git_action::git_output;

pub(super) fn git_bytes(repository: &Path, arguments: &[&str]) -> Result<Vec<u8>, GitError> {
    git_bytes_allow_exit_code(repository, arguments, 0)
}

pub(super) fn git_command(repository: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .args(["-c", "credential.interactive=never", "--literal-pathspecs"])
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .stdin(Stdio::null())
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_PREFIX")
        .env("GIT_OPTIONAL_LOCKS", "0");
    command
}

pub(super) fn git_bytes_allow_exit_code(
    repository: &Path,
    arguments: &[&str],
    allowed_failure_code: i32,
) -> Result<Vec<u8>, GitError> {
    let mut command = git_command(repository, arguments);
    let output = git_output(&mut command, Duration::from_secs(120))
        .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))?;
    if output.status.success() || output.status.code() == Some(allowed_failure_code) {
        Ok(output.stdout)
    } else {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        let kind = if message.contains("not a git repository") {
            GitErrorKind::NotRepository
        } else {
            GitErrorKind::Io
        };
        Err(GitError::new(kind, message))
    }
}

pub(super) fn git_text(repository: &Path, arguments: &[&str]) -> Result<String, GitError> {
    Ok(String::from_utf8_lossy(&git_bytes(repository, arguments)?).into_owned())
}

pub(super) fn git_common_directory(repository: &Path) -> Result<PathBuf, GitError> {
    let path = git_text(
        repository,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )?;
    PathBuf::from(path.trim())
        .canonicalize()
        .map_err(|error| GitError::new(GitErrorKind::Io, error.to_string()))
}

pub(super) fn git_repository_gate(repository: &Path) -> Result<Arc<Mutex<()>>, GitError> {
    type Gates = std::collections::HashMap<PathBuf, std::sync::Weak<Mutex<()>>>;
    static GATES: std::sync::OnceLock<Mutex<Gates>> = std::sync::OnceLock::new();
    let directory = git_common_directory(repository)?;
    let mut gates = GATES
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| GitError::new(GitErrorKind::Io, "Repositoryの操作lockが利用できません"))?;
    gates.retain(|_, gate| gate.strong_count() != 0);
    if let Some(gate) = gates.get(&directory).and_then(std::sync::Weak::upgrade) {
        return Ok(gate);
    }
    let gate = Arc::new(Mutex::new(()));
    gates.insert(directory, Arc::downgrade(&gate));
    Ok(gate)
}

pub(super) fn stable_path_hash(path: &Path) -> u64 {
    path.to_string_lossy()
        .bytes()
        .fold(0xcbf29ce484222325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
}
