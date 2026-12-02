#[cfg(target_os = "linux")]
use super::sampling::read_proc_stat;
use super::*;
#[cfg(not(windows))]
use sysinfo::{Pid, ProcessesToUpdate, System};

/// 登録時に OS のプロセストークンと開始識別子・表示用開始時刻（epoch 秒）を取得する。
/// 取得できない場合は None。呼び出し側は root を登録しない（fail-closed）。
pub(super) fn acquire_process_token(pid: u32) -> Option<(Arc<ProcessToken>, u64, u64)> {
    #[cfg(windows)]
    {
        // handle を最初に取得する。居ない PID ならここで失敗する（登録前競合）。
        let handle = win::WinProcessHandle::acquire(pid)?;
        let identity = handle.creation();
        let started_at_secs = win::filetime_to_epoch_secs(identity);
        Some((
            Arc::new(ProcessToken::Windows(handle)),
            identity,
            started_at_secs,
        ))
    }
    #[cfg(target_os = "linux")]
    {
        // pidfd を最初に取得する。ESRCH なら既に居ない（登録前競合）ので登録しない。
        let token = linux::PidFdToken::acquire(pid)?;
        // 開始識別子は /proc の boot 相対 ticks（壁時計に依存しない）。
        let identity = read_proc_stat(pid)?.1;
        // 表示用の開始時刻は sysinfo の値。取得できなければ 0（登録時刻で代用）。
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]));
        let started_at_secs = system
            .process(Pid::from_u32(pid))
            .map(|process| process.start_time())
            .unwrap_or(0);
        Some((
            Arc::new(ProcessToken::Linux(token)),
            identity,
            started_at_secs,
        ))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let pid = Pid::from_u32(pid);
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::Some(&[pid]));
        let process = system.process(pid)?;
        let identity = identity_of(process)?;
        Some((
            Arc::new(ProcessToken::Fallback { identity }),
            identity,
            process.start_time(),
        ))
    }
}

/// macOS など handle / pidfd 相当がないプラットフォームの終了。
/// 開始時刻の照合のみで確認するため、確認後から kill までの PID 再利用は検出できない
/// 残存リスクがある（docs/specs/architecture.md に記録する）。
#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn terminate_tree_fallback(pid: u32, identity: u64) -> Result<(), ProcessError> {
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::All);
    let Some(process) = system.process(Pid::from_u32(pid)) else {
        return Ok(());
    };
    // 所有した時点の開始識別子と一致しない PID は再利用された別プロセス。
    if identity_of(process) != Some(identity) {
        return Ok(());
    }
    // 子孫を先に止める。列挙は root の現在の親子関係だけを対象にする。
    let (nodes, _, _) = collect_tree(&system, &children_by_parent(&system), pid);
    let mut failed = false;
    for node in nodes.iter().rev().filter(|node| node.pid != pid) {
        if let Some(process) = system.process(Pid::from_u32(node.pid))
            && !process.kill()
            && system.process(Pid::from_u32(node.pid)).is_some()
        {
            failed = true;
        }
    }
    if let Some(root) = system.process(Pid::from_u32(pid))
        && !root.kill()
    {
        failed = true;
    }
    if failed {
        return Err(ProcessError::new(
            ProcessErrorKind::Io,
            "failed to terminate a process in the owned tree",
        ));
    }
    Ok(())
}
