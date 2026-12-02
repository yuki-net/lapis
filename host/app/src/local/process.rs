//! Local Host の process identity と lease。

use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
};

use super::{Error, Record};

pub(super) fn private_options() -> OpenOptions {
    let options = OpenOptions::new();
    #[cfg(unix)]
    let mut options = options;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options
}

pub(super) fn record_process_matches(record: &Record) -> io::Result<bool> {
    let Some(actual) = process_started_at(record.pid)? else {
        return Ok(false);
    };
    // 旧形式は同一性を証明できないため、通信失敗を理由に置換しない。
    match &record.started_at {
        Some(expected) => Ok(expected == &actual),
        None => Err(io::Error::other(
            "旧Local Hostの開始情報がありません。Hostを終了してから再起動してください",
        )),
    }
}

pub(super) fn host_record_active(record: &Record, directory: &Path) -> io::Result<bool> {
    if !record.managed_lease {
        return record_process_matches(record);
    }
    let lease = private_options()
        .read(true)
        .write(true)
        .open(directory.join("local-v1.lease"))?;
    match lease.try_lock() {
        Ok(()) => {
            lease.unlock()?;
            Ok(false)
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

pub(super) struct HostLease(pub(super) fs::File);

impl HostLease {
    pub(super) fn acquire(directory: &Path) -> Result<Self, Error> {
        let file = private_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("local-v1.lease"))?;
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for HostLease {
    fn drop(&mut self) {
        // fork等で複製されたFDが残っても、Hostの正常終了で所有権を解放する。
        let _ = self.0.unlock();
    }
}

#[cfg(windows)]
pub(super) fn process_started_at(pid: u32) -> io::Result<Option<String>> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, GetLastError, STILL_ACTIVE},
        System::Threading::{
            GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    };
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
            return Ok(None);
        }
        return Err(io::Error::last_os_error());
    }
    let mut code = 0;
    let mut started: FILETIME = unsafe { std::mem::zeroed() };
    let mut exited = started;
    let mut kernel = started;
    let mut user = started;
    let result = (|| {
        if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if code != STILL_ACTIVE as u32 {
            return Ok(None);
        }
        if unsafe { GetProcessTimes(process, &mut started, &mut exited, &mut kernel, &mut user) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        if exited.dwHighDateTime != 0 || exited.dwLowDateTime != 0 {
            return Ok(None);
        }
        Ok(Some(format!(
            "{}",
            (u64::from(started.dwHighDateTime) << 32) | u64::from(started.dwLowDateTime)
        )))
    })();
    unsafe {
        CloseHandle(process);
    }
    result
}
#[cfg(target_os = "linux")]
pub(super) fn process_started_at(pid: u32) -> io::Result<Option<String>> {
    if pid == 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // commには空白や括弧を含められるため、最後の閉じ括弧以降のfieldを読む。
    let fields = stat.rsplit_once(')').ok_or(io::ErrorKind::InvalidData)?.1;
    if matches!(fields.split_whitespace().next(), Some("Z" | "X" | "x")) {
        return Ok(None);
    }
    let start = fields
        .split_whitespace()
        .nth(19)
        .ok_or(io::ErrorKind::InvalidData)?;
    let start: u64 = start.parse().map_err(|_| io::ErrorKind::InvalidData)?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    Ok(Some(format!("{}:{start}", boot.trim())))
}

#[cfg(target_os = "macos")]
pub(super) fn process_started_at(pid: u32) -> io::Result<Option<String>> {
    let pid: libc::pid_t = pid.try_into().map_err(|_| io::ErrorKind::InvalidInput)?;
    if pid <= 0 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&info) as i32;
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if read == size {
        return Ok(Some(format!(
            "{}:{}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        )));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(None)
    } else {
        Err(error)
    }
}
