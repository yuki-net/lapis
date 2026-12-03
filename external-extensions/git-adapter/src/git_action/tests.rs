use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use super::validate::{GIT_OUTPUT_LIMIT, limit_git_output};
use crate::support::git_output;

#[test]
fn mutation_output_is_truncated_and_read_output_is_rejected() {
    let text = "あ".repeat(GIT_OUTPUT_LIMIT);
    let output = limit_git_output(true, text).unwrap();
    assert!(output.len() <= GIT_OUTPUT_LIMIT);
    assert!(output.contains("操作は完了しています"));
    assert!(limit_git_output(false, "x".repeat(GIT_OUTPUT_LIMIT + 1)).is_err());
}

#[test]
fn fetch_preserves_repository_ssh_command() {
    let root = tempfile::tempdir().unwrap();
    for args in [
        vec!["init"],
        vec![
            "config",
            "core.sshCommand",
            "printf 'SNOWFAIRY_CONFIGURED_SSH' >&2; exit 97",
        ],
    ] {
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(root.path())
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let output = git_output(
        Command::new("git")
            .arg("-C")
            .arg(root.path())
            .args(["fetch", "ssh://invalid.example/repository"])
            .env_remove("GIT_SSH_COMMAND")
            .env_remove("GIT_SSH")
            .stdin(Stdio::null()),
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("SNOWFAIRY_CONFIGURED_SSH"));
}

#[test]
fn timeout_stops_a_command_without_waiting_for_its_normal_exit() {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Start-Sleep -Seconds 30",
        ]);
        command
    };
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30"]);
        command
    };
    let started = Instant::now();
    let error = git_output(command.stdin(Stdio::null()), Duration::from_millis(100)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn git_output_captures_stdout_stderr_and_exit_code() {
    let output = git_output(
        Command::new("git").arg("--version").stdin(Stdio::null()),
        Duration::from_secs(10),
    )
    .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"git version"));
    assert!(output.stderr.is_empty());
}
