use sysinfo::{Pid, ProcessesToUpdate, System};

#[cfg(target_os = "linux")]
use super::sampling::{identity_of, parse_proc_stat, parse_starttime_ticks};

use super::*;
use protocol_types::process::ProcessKind;
use std::{process::Command, time::Instant};

fn spawn_sleeper() -> std::process::Child {
    #[cfg(windows)]
    {
        Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .spawn()
            .expect("spawn powershell sleeper")
    }
    #[cfg(not(windows))]
    {
        Command::new("sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .expect("spawn sh sleeper")
    }
}

fn spawn_tree() -> std::process::Child {
    #[cfg(windows)]
    {
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                "$p = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep -Seconds 30' -PassThru; Start-Sleep -Seconds 30",
            ])
            .spawn()
            .expect("spawn powershell process tree")
    }
    #[cfg(not(windows))]
    {
        Command::new("sh")
            .args(["-c", "sleep 30 & sleep 30"])
            .spawn()
            .expect("spawn sh process tree")
    }
}

fn process_alive(pid: u32) -> bool {
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::All);
    system
        .process(Pid::from_u32(pid))
        // 親が wait するまでの zombie は実行中ではない。
        .is_some_and(|process| process.status() != sysinfo::ProcessStatus::Zombie)
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

fn root(registry: &LocalProcessRegistry, workspace: &str, pid: u32) -> ProcessRootId {
    registry
        .register(ProcessRootSpec {
            workspace: Some(WorkspaceId::new(workspace)),
            kind: ProcessKind::Terminal,
            owner: ProcessOwner::terminal("terminal-test"),
            pid,
            label: "test".into(),
        })
        .unwrap()
}

fn spec(pid: u32) -> ProcessRootSpec {
    ProcessRootSpec {
        workspace: Some(WorkspaceId::new("workspace-a")),
        kind: ProcessKind::Terminal,
        owner: ProcessOwner::terminal("terminal-test"),
        pid,
        label: "test".into(),
    }
}

#[test]
fn snapshot_contains_only_registered_roots_and_their_children() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let workspace = WorkspaceId::new("workspace-a");
    let mut child = spawn_sleeper();
    let root_id = root(&registry, "workspace-a", child.id());

    assert!(wait_until(|| {
        let snapshot = registry.snapshot(Some(&workspace));
        snapshot.roots.iter().any(|root| {
            root.root_id == root_id
                && root.state == ProcessState::Running
                && !root.samples.is_empty()
        })
    }));
    let snapshot = registry.snapshot(Some(&workspace));
    assert!(
        snapshot
            .roots
            .iter()
            .any(|root| root.kind == ProcessKind::Host && !root.terminable)
    );
    let owned = snapshot
        .roots
        .iter()
        .find(|root| root.root_id == root_id)
        .expect("registered root is listed");
    assert_eq!(owned.origin, ProcessOrigin::Host);
    assert_eq!(owned.owner, ProcessOwner::terminal("terminal-test"));
    assert!(owned.terminable);
    assert!(!owned.nodes.is_empty());

    registry.terminate(Some(&workspace), &root_id).unwrap();
    assert!(wait_until(|| child.try_wait().unwrap().is_some()));
}

#[test]
fn termination_includes_descendants() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let workspace = WorkspaceId::new("workspace-a");
    let mut child = spawn_tree();
    let root_id = root(&registry, "workspace-a", child.id());
    assert!(wait_until(|| {
        registry
            .snapshot(Some(&workspace))
            .roots
            .iter()
            .find(|root| root.root_id == root_id)
            .is_some_and(|root| root.nodes.len() >= 2)
    }));
    let pids = registry
        .snapshot(Some(&workspace))
        .roots
        .iter()
        .find(|root| root.root_id == root_id)
        .expect("registered root is listed")
        .nodes
        .iter()
        .map(|node| node.pid)
        .collect::<Vec<_>>();
    registry.terminate(Some(&workspace), &root_id).unwrap();
    assert!(wait_until(|| child.try_wait().unwrap().is_some()));
    assert!(wait_until(|| pids.iter().all(|pid| !process_alive(*pid))));
}

// 同一秒内の PID 再利用: 秒単位の開始時刻では同じに見える値でも、
// 作成トークンが違えば別プロセスとして拒否する。
#[test]
fn identity_match_rejects_tokens_that_differ_below_second_resolution() {
    assert!(identity_matches(42, 42));
    assert!(!identity_matches(42, 43));
    assert!(!identity_matches(0, 0));
    #[cfg(windows)]
    {
        // 同一秒内の別 FILETIME（100ns 精度）は epoch 秒では同じでもトークンは違う。
        let base = 116_444_736_000_000_000 + 1_750_000_000 * 10_000_000;
        let same_second = base + 9_999_999;
        assert_eq!(
            win::filetime_to_epoch_secs(base),
            win::filetime_to_epoch_secs(same_second)
        );
        assert!(!identity_matches(base, same_second));
    }
    #[cfg(target_os = "linux")]
    {
        // starttime ticks（10ms 精度）も同一秒内の別プロセスでは別の値になる。
        assert!(!identity_matches(1_000, 1_099));
    }
}

// 登録前競合: 登録時にプロセスが既に消えている（PID が再利用され得る）場合は
// トークンを取得できず、root を登録しない。
#[test]
fn registration_refuses_a_pid_that_disappeared_before_registration() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let mut child = spawn_sleeper();
    let pid = child.id();
    child.kill().unwrap();
    let _ = child.wait();
    drop(child);
    assert!(wait_until(|| acquire_process_token(pid).is_none()));
    let error = registry.register(spec(pid)).unwrap_err();
    assert_eq!(error.kind(), ProcessErrorKind::Io);
    assert!(
        registry
            .snapshot(None)
            .roots
            .iter()
            .all(|root| root.pid != pid)
    );
}

// 確認後競合（Windows）: handle が無効化された、または作成時刻が一致しない
// （同一秒内に PID が再利用された別プロセス相当）場合は終了を拒否する。
#[cfg(windows)]
#[test]
fn windows_termination_refuses_an_invalid_or_mismatched_token() {
    let pid = std::process::id();
    let token = win::WinProcessHandle::acquire(pid).expect("own process handle");
    let creation = token.creation();
    assert!(token.verify());
    assert!(token.is_alive());
    assert!(creation > 0);

    // handle が閉じられた場合（確認後にトークンが無効化された）は終了を拒否する。
    let invalid = win::terminate_verified(win::null_handle(), creation, pid);
    assert!(invalid.is_err());
    assert!(process_alive(pid));

    // 作成時刻が一致しない場合も kill せずに抜ける。同一秒内の差分でも検出できる。
    let same_second = creation + 1;
    assert_eq!(
        win::filetime_to_epoch_secs(creation),
        win::filetime_to_epoch_secs(same_second)
    );
    let mismatched = win::terminate_verified(token.handle(), same_second, pid);
    assert!(mismatched.is_ok());
    assert!(process_alive(pid));

    drop(token);
}

// 確認後競合（Linux）: pidfd が無効化された場合は終了を拒否し、
// 既に終了したプロセスの pidfd は「居ない」として扱う。
#[cfg(target_os = "linux")]
#[test]
fn linux_termination_refuses_an_invalid_token() {
    let pid = std::process::id();
    let fd = linux::pidfd_open(pid).expect("pidfd for own process");
    assert!(linux::is_alive_fd(fd));

    // 閉じられた fd（確認後にトークンが無効化された場合）は終了を拒否する。
    let invalid = linux::terminate_verified(-1, pid, 0);
    assert!(invalid.is_err());
    assert!(process_alive(pid));

    // 既に終了したプロセスの pidfd は ESRCH で成功（何も殺さない）として扱う。
    let mut child = spawn_sleeper();
    let child_pid = child.id();
    let child_fd = linux::pidfd_open(child_pid).expect("pidfd for child");
    child.kill().unwrap();
    let _ = child.wait();
    assert!(wait_until(|| !process_alive(child_pid)));
    assert!(linux::terminate_verified(child_fd, child_pid, u64::MAX).is_ok());

    unsafe { libc::close(fd) };
    unsafe { libc::close(child_fd) };
}

// 所有外プロセスを終了しないことの回帰（その他プラットフォームの従来方式）。
#[cfg(not(any(windows, target_os = "linux")))]
#[test]
fn termination_refuses_a_reused_pid_identity() {
    let pid = std::process::id();
    let (_, identity, _) = acquire_process_token(pid).expect("current process token");
    terminate_tree_fallback(pid, identity.saturating_add(1)).unwrap();
    assert!(process_alive(pid));
}

// 回帰: 登録時に確定した識別子と、サンプリング・終了が比較する識別子が同じ値になること。
#[test]
fn registration_and_sampling_compare_the_same_identity() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let workspace = WorkspaceId::new("workspace-a");
    let mut child = spawn_sleeper();
    let pid = child.id();
    let root_id = root(&registry, "workspace-a", pid);

    let registered = {
        let state = registry.inner.lock().unwrap();
        state.roots.get(&root_id).expect("registered root").identity
    };
    let (_, current, _) = acquire_process_token(pid).expect("current process token");
    assert_eq!(registered, current);

    // 識別子が一致する間は running のまま。時計由来の値で比較するとここで exited になる。
    assert!(wait_until(|| {
        registry
            .snapshot(Some(&workspace))
            .roots
            .iter()
            .any(|root| root.root_id == root_id && root.state == ProcessState::Running)
    }));

    child.kill().unwrap();
    let _ = child.wait();
}

// 終了操作が登録時の OS トークン経由で行われること。
#[test]
fn termination_uses_the_token_acquired_at_registration() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let mut child = spawn_sleeper();
    let pid = child.id();
    let root_id = root(&registry, "workspace-a", pid);
    let (token, identity) = {
        let state = registry.inner.lock().unwrap();
        let root = state.roots.get(&root_id).expect("registered root");
        (Arc::clone(&root.token), root.identity)
    };
    token.terminate_tree(pid, identity).unwrap();
    assert!(wait_until(|| child.try_wait().unwrap().is_some()));
}

// 回帰: Linux では `/proc/<pid>/stat` の boot 相対 ticks を識別子に使う。
#[cfg(target_os = "linux")]
#[test]
fn identity_is_the_boot_relative_starttime_of_proc_stat() {
    let pid = std::process::id();
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("/proc stat");
    let starttime: u64 = stat[stat.rfind(')').expect("comm") + 1..]
        .split_whitespace()
        .nth(19)
        .expect("starttime")
        .parse()
        .expect("starttime ticks");

    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]));
    let process = system.process(Pid::from_u32(pid)).expect("process");
    assert_eq!(identity_of(process), Some(starttime));
}

#[cfg(target_os = "linux")]
#[test]
fn starttime_ticks_are_parsed_after_a_comm_with_spaces() {
    let stat = "1234 (sleep 30) S 1 1234 1234 0 -1 4194560 100 0 0 0 0 0 0 0 20 0 1 0 98765 0 0";
    assert_eq!(parse_starttime_ticks(stat), Some(98_765));
    assert_eq!(parse_proc_stat(stat), Some((1, 98_765)));
    assert_eq!(parse_starttime_ticks("1234 (short) S 1"), None);
}

#[test]
fn registration_rejects_a_process_whose_identity_is_unknown() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let error = registry.register(spec(u32::MAX)).unwrap_err();
    assert_eq!(error.kind(), ProcessErrorKind::Io);
    assert!(
        registry
            .snapshot(None)
            .roots
            .iter()
            .all(|root| root.pid != u32::MAX)
    );
}

#[test]
fn another_workspace_cannot_terminate_or_see_the_root() {
    let registry =
        LocalProcessRegistry::with_interval(ProcessOrigin::Host, Duration::from_millis(25));
    let mut child = spawn_sleeper();
    let root_id = root(&registry, "workspace-b", child.id());

    assert!(
        registry
            .snapshot(Some(&WorkspaceId::new("workspace-a")))
            .roots
            .iter()
            .all(|root| root.root_id != root_id)
    );
    let error = registry
        .terminate(Some(&WorkspaceId::new("workspace-a")), &root_id)
        .unwrap_err();
    assert_eq!(error.kind(), ProcessErrorKind::NotOwned);
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn host_and_desktop_roots_are_not_terminable() {
    let registry = LocalProcessRegistry::new(ProcessOrigin::Desktop);
    let snapshot = registry.snapshot(None);
    let own = snapshot
        .roots
        .iter()
        .find(|root| root.kind == ProcessKind::Desktop)
        .unwrap();
    assert!(!own.terminable);
    let error = registry.terminate(None, &own.root_id).unwrap_err();
    assert_eq!(error.kind(), ProcessErrorKind::NotOwned);
}

#[test]
fn exited_roots_are_kept_for_a_short_while_then_removed() {
    let registry = LocalProcessRegistry::with_settings(
        ProcessOrigin::Host,
        Duration::from_millis(25),
        SAMPLE_RETENTION,
        Duration::from_millis(100),
    );
    let workspace = WorkspaceId::new("workspace-a");
    let mut child = spawn_sleeper();
    let pid = child.id();
    let root_id = root(&registry, "workspace-a", pid);
    assert!(wait_until(|| registry
        .snapshot(Some(&workspace))
        .roots
        .iter()
        .any(
            |root| root.root_id == root_id && root.state == ProcessState::Running
        )));
    child.kill().unwrap();
    let _ = child.wait();
    assert!(wait_until(|| registry
        .snapshot(Some(&workspace))
        .roots
        .iter()
        .any(
            |root| root.root_id == root_id && root.state == ProcessState::Exited
        )));
    assert!(wait_until(|| registry
        .snapshot(Some(&workspace))
        .roots
        .iter()
        .all(|root| root.root_id != root_id)));
}
