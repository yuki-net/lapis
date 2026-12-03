use protocol_types::process::pty::{
    PtyAttachmentId, PtyOwnerId, PtyService, PtySessionId, PtySize, PtySpawn,
};

use super::*;
use std::sync::{Arc, Mutex, mpsc};

#[test]
fn output_limit_exposes_lost_bytes_and_ordered_offsets() {
    let mut output = Output::default();
    output.append(b"abc", 5);
    output.append(b"defg", 5);
    let first = output.read(0, 2).unwrap();
    assert_eq!(first.bytes, b"cd");
    assert_eq!(first.lost_before, Some(2));
    assert_eq!(first.next, 4);
    let rest = output.read(first.next, 5).unwrap();
    assert_eq!(rest.bytes, b"efg");
    assert_eq!(rest.next, 7);
    assert_eq!(rest.lost_before, None);
    assert!(output.read(8, 1).is_err());
    assert!(output.read(7, 0).is_err());
}

#[test]
fn blocking_resource_drop_does_not_block_the_caller() {
    struct BlockingDrop {
        started: mpsc::Sender<()>,
        release: Arc<Mutex<mpsc::Receiver<()>>>,
    }

    impl Drop for BlockingDrop {
        fn drop(&mut self) {
            let _ = self.started.send(());
            let _ = self
                .release
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv();
        }
    }

    let (started, observed) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let worker = drop_in_background(BlockingDrop {
        started,
        release: Arc::new(Mutex::new(released)),
    })
    .unwrap();
    observed
        .recv_timeout(std::time::Duration::from_secs(1))
        .expect("resource drop did not start in the background");
    release.send(()).unwrap();
    worker.join().unwrap();
}

fn command() -> PtySpawn {
    let (program, args): (&str, Vec<&str>) = if cfg!(windows) {
        (
            "cmd.exe",
            vec![
                "/D",
                "/Q",
                "/C",
                "echo pty-ready & set /p x= & echo pty-done",
            ],
        )
    } else {
        (
            "sh",
            vec!["-c", "printf 'pty-ready\\n'; read x; printf 'pty-done\\n'"],
        )
    };
    PtySpawn {
        program: program.to_owned(),
        args: args.into_iter().map(str::to_owned).collect(),
        env: BTreeMap::new(),
        cwd: std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        size: PtySize {
            columns: 80,
            rows: 24,
        },
    }
}

fn wait_for(
    service: &LocalPtyService,
    owner: &PtyOwnerId,
    id: &PtySessionId,
    attachment: &PtyAttachmentId,
    mut cursor: u64,
    needle: &[u8],
) -> (u64, bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let mut accumulated = Vec::new();
    let mut answered_cursor_query = false;
    while std::time::Instant::now() < deadline {
        let result = service
            .wait_read(owner, id, attachment, cursor, 4096, 200)
            .unwrap();
        assert!(result.lost_before.is_none());
        assert!(result.read_error.is_none(), "{:?}", result.read_error);
        assert!(result.write_error.is_none(), "{:?}", result.write_error);
        accumulated.extend_from_slice(&result.bytes);
        cursor = result.next;
        // Windows ConPTY は初期化時に DSR を発行する。解釈・応答は利用側の責務。
        if !answered_cursor_query && accumulated.windows(4).any(|bytes| bytes == b"\x1b[6n") {
            service.write(owner, id, attachment, b"\x1b[1;1R").unwrap();
            answered_cursor_query = true;
        }
        if accumulated
            .windows(needle.len())
            .any(|bytes| bytes == needle)
        {
            return (cursor, result.exited.is_some());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!(
        "expected {:?} in {:?}",
        String::from_utf8_lossy(needle),
        String::from_utf8_lossy(&accumulated)
    );
}

#[test]
fn process_survives_detach_and_is_isolated_by_owner() {
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.a".into());
    let other = PtyOwnerId("extension.b".into());
    let first = PtyAttachmentId("client-1".into());
    let second = PtyAttachmentId("client-2".into());
    let id = service.spawn(&owner, command()).unwrap();
    assert!(service.attach(&other, &id, first.clone()).is_err());
    service.attach(&owner, &id, first.clone()).unwrap();
    let (cursor, _) = wait_for(&service, &owner, &id, &first, 0, b"pty-ready");
    service.detach(&owner, &id, &first).unwrap();
    assert!(service.write(&owner, &id, &first, b"denied\r\n").is_err());
    service.attach(&owner, &id, second.clone()).unwrap();
    assert!(service.forget(&owner, &id).is_err());
    service
        .resize(
            &owner,
            &id,
            &second,
            PtySize {
                columns: 100,
                rows: 30,
            },
        )
        .unwrap();
    service.write(&owner, &id, &second, b"hello\r\n").unwrap();
    let (cursor, exited) = wait_for(&service, &owner, &id, &second, cursor, b"pty-done");
    if !exited {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut position = cursor;
        loop {
            let result = service
                .wait_read(&owner, &id, &second, position, 4096, 200)
                .unwrap();
            position = result.next;
            if result.exited.is_some() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "child did not exit");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    service.detach(&owner, &id, &second).unwrap();
    assert!(service.forget(&other, &id).is_err());
    service.forget(&owner, &id).unwrap();
    assert!(service.attach(&owner, &id, second).is_err());
}

#[test]
fn closing_owner_stops_process_even_when_session_is_referenced() {
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.a".into());
    let attachment = PtyAttachmentId("client".into());
    let id = service.spawn(&owner, command()).unwrap();
    service.attach(&owner, &id, attachment.clone()).unwrap();
    wait_for(&service, &owner, &id, &attachment, 0, b"pty-ready");
    // セッションへの参照が残っていても終了を要求する。
    let session = service.session(&owner, &id).unwrap();
    service.close_owner(&owner).unwrap();
    assert_eq!(service.session_count(&owner).unwrap(), 0);
    assert!(session.require_attachment(&attachment).is_err());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if session
            .process
            .lock()
            .unwrap()
            .refresh_exit()
            .unwrap()
            .is_some()
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "child did not exit");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn active_directory_tracks_a_running_process_until_it_exits() {
    let workspace = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let child = workspace.path().join("worktree");
    std::fs::create_dir(&child).unwrap();
    let mut spawn = command();
    spawn.cwd = child.to_string_lossy().into_owned();
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.a".into());
    let attachment = PtyAttachmentId("client".into());
    let id = service.spawn(&owner, spawn).unwrap();
    service.attach(&owner, &id, attachment.clone()).unwrap();
    wait_for(&service, &owner, &id, &attachment, 0, b"pty-ready");
    assert!(service.active_in(workspace.path()).unwrap());
    assert!(service.active_in(&child).unwrap());
    assert!(!service.active_in(other.path()).unwrap());
    service.kill(&owner, &id, &attachment).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while service.active_in(workspace.path()).unwrap() {
        assert!(std::time::Instant::now() < deadline, "child did not exit");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(service.session_count(&owner).unwrap(), 1);
    service.close_owner(&owner).unwrap();
}

#[test]
fn invalid_pty_area_is_rejected_before_start_or_resize() {
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.a".into());
    let mut oversized = command();
    oversized.size = PtySize {
        columns: 4096,
        rows: 4096,
    };
    assert!(service.spawn(&owner, oversized).is_err());
    assert_eq!(service.session_count(&owner).unwrap(), 0);
    let error = service
        .resize(
            &owner,
            &PtySessionId("missing".into()),
            &PtyAttachmentId("client".into()),
            PtySize {
                columns: 4096,
                rows: 4096,
            },
        )
        .unwrap_err();
    assert_eq!(error.0, "invalid PTY size");
    assert!(valid_size(PtySize {
        columns: 1024,
        rows: 256
    }));
    assert!(!valid_size(PtySize {
        columns: 1025,
        rows: 256
    }));
}

#[test]
fn stopping_an_extension_reclaims_only_its_pty_sessions() {
    let service = LocalPtyService::default();
    let first = PtyOwnerId("extension.first".into());
    let second = PtyOwnerId("extension.second".into());
    let attachment = PtyAttachmentId("client".into());
    let first_id = service.spawn(&first, command()).unwrap();
    let second_id = service.spawn(&second, command()).unwrap();
    service
        .attach(&first, &first_id, attachment.clone())
        .unwrap();
    service
        .attach(&second, &second_id, attachment.clone())
        .unwrap();
    wait_for(&service, &first, &first_id, &attachment, 0, b"pty-ready");
    let (cursor, _) = wait_for(&service, &second, &second_id, &attachment, 0, b"pty-ready");
    service.close_owner(&first).unwrap();
    assert!(
        service
            .write(&first, &first_id, &attachment, b"ignored")
            .is_err()
    );
    service
        .write(&second, &second_id, &attachment, b"continue\r\n")
        .unwrap();
    wait_for(
        &service,
        &second,
        &second_id,
        &attachment,
        cursor,
        b"pty-done",
    );
    service.close_owner(&second).unwrap();
}

#[test]
fn kill_reports_exit_after_remaining_output_and_allows_cleanup() {
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.a".into());
    let attachment = PtyAttachmentId("client".into());
    let id = service.spawn(&owner, command()).unwrap();
    service.attach(&owner, &id, attachment.clone()).unwrap();
    let (mut cursor, _) = wait_for(&service, &owner, &id, &attachment, 0, b"pty-ready");
    service.kill(&owner, &id, &attachment).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        let result = service
            .wait_read(&owner, &id, &attachment, cursor, 4096, 200)
            .unwrap();
        cursor = result.next;
        if result.exited.is_some() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "killed child did not exit"
        );
    }
    service.detach(&owner, &id, &attachment).unwrap();
    service.forget(&owner, &id).unwrap();
}

#[cfg(windows)]
#[test]
fn killing_pty_terminates_the_spawned_process_tree() {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    let directory = tempfile::tempdir().unwrap();
    let pid_file = directory.path().join("child.pid");
    let path = pid_file.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$p=Start-Process -FilePath cmd.exe -ArgumentList '/D','/C','ping -n 120 127.0.0.1 >nul' -WindowStyle Hidden -PassThru; [IO.File]::WriteAllText('{path}', $p.Id.ToString()); Write-Output 'child-ready'; Start-Sleep -Seconds 120"
    );
    let mut spawn = command();
    spawn.program = "powershell.exe".into();
    spawn.args = vec!["-NoProfile".into(), "-Command".into(), script];
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.example".into());
    let attachment = PtyAttachmentId("client".into());
    let id = service.spawn(&owner, spawn).unwrap();
    service.attach(&owner, &id, attachment.clone()).unwrap();
    wait_for(&service, &owner, &id, &attachment, 0, b"child-ready");
    let pid: u32 = std::fs::read_to_string(pid_file).unwrap().parse().unwrap();
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    assert!(!handle.is_null(), "child process must exist");
    assert_eq!(unsafe { WaitForSingleObject(handle, 0) }, WAIT_TIMEOUT);
    let result = service.kill(&owner, &id, &attachment);
    let exited = unsafe { WaitForSingleObject(handle, 10_000) };
    unsafe { CloseHandle(handle) };
    result.unwrap();
    assert_eq!(
        exited, WAIT_OBJECT_0,
        "child process survived PTY termination"
    );
}

#[cfg(windows)]
#[test]
fn crashed_host_fixture() {
    let Some(directory) = std::env::var_os("SNOWFAIRY_PTY_TEST_DIRECTORY") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    let path = directory
        .join("child.pid")
        .to_string_lossy()
        .replace('\'', "''");
    let script = format!(
        "$p=Start-Process -FilePath cmd.exe -ArgumentList '/D','/C','ping -n 120 127.0.0.1 >nul' -WindowStyle Hidden -PassThru; [IO.File]::WriteAllText('{path}', $p.Id.ToString()); Write-Output 'child-ready'; Start-Sleep -Seconds 120"
    );
    let mut spawn = command();
    spawn.program = "powershell.exe".into();
    spawn.args = vec!["-NoProfile".into(), "-Command".into(), script];
    let service = LocalPtyService::default();
    let owner = PtyOwnerId("extension.example".into());
    let attachment = PtyAttachmentId("client".into());
    let id = service.spawn(&owner, spawn).unwrap();
    service.attach(&owner, &id, attachment.clone()).unwrap();
    wait_for(&service, &owner, &id, &attachment, 0, b"child-ready");
    std::fs::write(directory.join("ready"), b"ready").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(120));
}

#[cfg(windows)]
#[test]
fn host_crash_terminates_pty_process_tree() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    struct KillOnDrop(std::process::Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let directory = tempfile::tempdir().unwrap();
    let mut host = KillOnDrop(
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "pty::tests::crashed_host_fixture"])
            .env("SNOWFAIRY_PTY_TEST_DIRECTORY", directory.path())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !directory.path().join("ready").exists() {
        assert!(
            host.0.try_wait().unwrap().is_none(),
            "fixture exited before starting PTY"
        );
        assert!(
            std::time::Instant::now() < deadline,
            "fixture did not start PTY"
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let pid: u32 = std::fs::read_to_string(directory.path().join("child.pid"))
        .unwrap()
        .parse()
        .unwrap();
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    assert!(!handle.is_null());
    assert_eq!(unsafe { WaitForSingleObject(handle, 0) }, WAIT_TIMEOUT);
    host.0.kill().unwrap();
    host.0.wait().unwrap();
    let exited = unsafe { WaitForSingleObject(handle, 10_000) };
    unsafe { CloseHandle(handle) };
    assert_eq!(exited, WAIT_OBJECT_0, "PTY descendant survived Host crash");
}
