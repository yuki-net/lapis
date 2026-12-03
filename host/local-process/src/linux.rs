use std::io;
use std::os::unix::io::RawFd;

use sysinfo::{ProcessesToUpdate, System};

use super::{ProcessError, ProcessErrorKind};

/// 登録時に開いた pidfd。Drop で閉じる。
///
/// pidfd はカーネルがプロセスに固定するため、PID が再利用されても別プロセスを
/// 指すことはない。
pub struct PidFdToken {
    fd: RawFd,
}

impl Drop for PidFdToken {
    fn drop(&mut self) {
        if self.fd >= 0 {
            unsafe { libc::close(self.fd) };
        }
    }
}

/// pidfd を開く。対象が居なければ ESRCH で Err。
pub fn pidfd_open(pid: u32) -> io::Result<RawFd> {
    let result = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0_u32) };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result as RawFd)
    }
}

/// pidfd にシグナルを送る。pidfd が指すプロセスにのみ届く（PID の再解決なし）。
pub fn pidfd_send_signal(pidfd: RawFd, signal: libc::c_int) -> io::Result<()> {
    let result = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            pidfd,
            signal,
            std::ptr::null::<libc::siginfo_t>(),
            0_usize,
        )
    };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// pidfd が指すプロセスがまだ生きているか（シグナル 0 で確認）。
pub fn is_alive_fd(fd: RawFd) -> bool {
    match pidfd_send_signal(fd, 0) {
        Ok(()) => true,
        // EPERM は「居るが送れない」= 生存。ESRCH は終了、EBADF は無効なトークン。
        Err(error) => error.raw_os_error() == Some(libc::EPERM),
    }
}

impl PidFdToken {
    /// 登録時に pid の pidfd を開く。失敗時は None（呼び出し側は fail-closed で登録しない）。
    pub fn acquire(pid: u32) -> Option<Self> {
        pidfd_open(pid).ok().map(|fd| Self { fd })
    }

    pub fn is_alive(&self) -> bool {
        is_alive_fd(self.fd)
    }

    /// root とその子孫を pidfd 経由で終了する。
    pub fn terminate_tree(&self, root_pid: u32, root_identity: u64) -> Result<(), ProcessError> {
        terminate_verified(self.fd, root_pid, root_identity)
    }
}

/// 登録時の pidfd に対して root とその子孫を終了する。kill(pid) への再解決は行わない。
pub fn terminate_verified(
    fd: RawFd,
    root_pid: u32,
    root_identity: u64,
) -> Result<(), ProcessError> {
    if fd < 0 {
        return Err(ProcessError::new(
            ProcessErrorKind::Io,
            "process token is no longer valid",
        ));
    }
    match pidfd_send_signal(fd, 0) {
        Ok(()) => {}
        // 既に終了している。
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => return Ok(()),
        // 確認後競合: トークンが無効化されていれば fail-closed で終了しない。
        Err(error) if error.raw_os_error() == Some(libc::EBADF) => {
            return Err(ProcessError::new(
                ProcessErrorKind::Io,
                "process token is no longer valid",
            ));
        }
        // EPERM などはこの後 SIGKILL を試みる。
        Err(_) => {}
    }
    let mut failed = false;
    // root が生きていれば root_pid は再利用されていないため、その子孫だけを列挙する。
    if is_alive_fd(fd)
        && super::sampling::read_proc_stat(root_pid).map(|(_, ticks)| ticks) == Some(root_identity)
    {
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::All);
        let children = super::children_by_parent(&system);
        let (nodes, _, _) = super::collect_tree(&system, &children, root_pid);
        // 子孫を先に止める。
        for node in nodes.iter().rev().filter(|node| node.pid != root_pid) {
            if !terminate_descendant(node.pid, node.parent_pid) {
                failed = true;
            }
        }
    }
    // root は登録時の pidfd で終了する。
    if pidfd_send_signal(fd, libc::SIGKILL).is_err() {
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

/// 列挙した子孫を pidfd で終了する。pidfd_open の前後で /proc の starttime と ppid を
/// 読み、一致した場合だけその pidfd に SIGKILL を送る（間の PID 再利用を検出する）。
fn terminate_descendant(pid: u32, parent_pid: Option<u32>) -> bool {
    let Some((ppid, before)) = super::sampling::read_proc_stat(pid) else {
        return true; // 既に消えている
    };
    if Some(ppid) != parent_pid {
        return true; // 親が一致しない別プロセス
    }
    let Ok(fd) = pidfd_open(pid) else {
        return true; // ESRCH: 既に消えている
    };
    let verified = super::sampling::read_proc_stat(pid) == Some((ppid, before));
    let result = if verified {
        pidfd_send_signal(fd, libc::SIGKILL).is_ok()
    } else {
        // pidfd_open までに PID が再利用されていた。別プロセスは終了しない。
        true
    };
    unsafe { libc::close(fd) };
    result
}
