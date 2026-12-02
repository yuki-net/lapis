use std::{
    env,
    io::Read,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// 全Git操作を非対話で実行し、期限超過時は子プロセスも終了する。
pub(crate) fn git_output(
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
