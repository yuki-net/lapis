use std::{
    env,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use ext_git_contract::{GitError, GitErrorKind};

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

/// 全Git操作を非対話で実行し、期限超過時は子プロセスも終了する。
pub(super) fn git_output(
    command: &mut Command,
    timeout: Duration,
) -> std::io::Result<std::process::Output> {
    let configured_env = |name: &str| {
        command
            .get_envs()
            .find(|(key, _)| *key == name)
            .map_or_else(|| env::var_os(name).is_some(), |(_, value)| value.is_some())
    };
    if command
        .get_args()
        .any(|arg| arg == "fetch" || arg == "pull" || arg == "push")
        && !configured_env("GIT_SSH_COMMAND")
        && !configured_env("GIT_SSH")
    {
        let mut probe = Command::new(command.get_program());
        if let Some(directory) = command.get_current_dir() {
            probe.current_dir(directory);
        }
        let mut args = command.get_args();
        while let Some(arg) = args.next() {
            if arg == "-C"
                && let Some(root) = args.next()
            {
                probe.arg("-C").arg(root);
            }
        }
        for (key, value) in command.get_envs() {
            if let Some(value) = value {
                probe.env(key, value);
            } else {
                probe.env_remove(key);
            }
        }
        probe
            .args(["config", "--get", "core.sshCommand"])
            .stdin(Stdio::null());
        let configured = run_output(&mut probe, timeout)?;
        if configured.status.code() == Some(1) {
            command.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
        } else if !configured.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&configured.stderr).into_owned(),
            ));
        }
    }
    run_output(command, timeout)
}

fn run_output(command: &mut Command, timeout: Duration) -> std::io::Result<std::process::Output> {
    use std::io::{Seek, SeekFrom};
    // pipeを保持する認証ヘルパーを待ち続けないよう、出力は一時ファイルへ捕捉する。
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn()?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => thread::sleep(Duration::from_millis(10)),
            result => {
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    let _ = Command::new("taskkill")
                        .args(["/F", "/T", "/PID", &child.id().to_string()])
                        .creation_flags(0x08000000)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                #[cfg(unix)]
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", "--", &format!("-{}", child.id())])
                    .status();
                let _ = child.kill();
                let _ = child.wait();
                return Err(result.err().unwrap_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "Git操作が120秒以内に完了しませんでした。状態を更新して確認してください",
                    )
                }));
            }
        }
    };
    stdout.seek(SeekFrom::Start(0))?;
    stderr.seek(SeekFrom::Start(0))?;
    let mut output = std::process::Output {
        status,
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    stdout.read_to_end(&mut output.stdout)?;
    stderr.read_to_end(&mut output.stderr)?;
    Ok(output)
}
