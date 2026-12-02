use sysinfo::{Pid, ProcessesToUpdate, System};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, TerminateProcess,
};

use super::{ProcessError, ProcessErrorKind};

/// `GetExitCodeProcess` が返す「実行中」の終了コード（STILL_ACTIVE）。
const STILL_ACTIVE: u32 = 259;

/// 登録時に開いたプロセス handle。Drop で閉じる。
///
/// handle はカーネルがプロセスオブジェクトに固定するため、PID が再利用されても
/// 別プロセスを指すことはない。
pub struct WinProcessHandle {
    handle: HANDLE,
    /// 作成時刻の FILETIME。100ns 精度で、同一秒内の PID 再利用も区別できる。
    creation: u64,
}

// handle はカーネルオブジェクトへの参照なので、スレッド間で共有しても安全。
unsafe impl Send for WinProcessHandle {}
unsafe impl Sync for WinProcessHandle {}

impl Drop for WinProcessHandle {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// Windows のプロセス作成時刻 FILETIME を 64bit にまとめる。
fn filetime_to_u64(time: &FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

/// Windows FILETIME（1601-01-01 起点、100ns 単位）を UNIX epoch 秒に変換する。
pub fn filetime_to_epoch_secs(filetime: u64) -> u64 {
    /// 1601-01-01 から 1970-01-01 までの 100ns 単位の差。
    const EPOCH_1601_TO_1970_100NS: u64 = 116_444_736_000_000_000;
    filetime.saturating_sub(EPOCH_1601_TO_1970_100NS) / 10_000_000
}

/// handle から作成時刻を読む。handle が無効なら None。
fn read_creation(handle: HANDLE) -> Option<u64> {
    unsafe {
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        if GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) == 0 {
            return None;
        }
        let creation = filetime_to_u64(&creation);
        (creation != 0).then_some(creation)
    }
}

/// handle が指すプロセスがまだ実行中か。
fn is_alive_handle(handle: HANDLE) -> bool {
    if handle.is_null() {
        return false;
    }
    unsafe {
        let mut code = 0_u32;
        GetExitCodeProcess(handle, &mut code) != 0 && code == STILL_ACTIVE
    }
}

/// handle に対してプロセスを終了する。PID の再解決は行わない。
fn terminate_handle_raw(handle: HANDLE) -> Result<(), ()> {
    unsafe {
        if TerminateProcess(handle, 1) != 0 {
            return Ok(());
        }
        // 既に終了しているプロセスへの TerminateProcess は失敗するが、
        // 「もう居ない」という意味なので成功とみなす。
        if is_alive_handle(handle) {
            Err(())
        } else {
            Ok(())
        }
    }
}

impl WinProcessHandle {
    /// 登録時に pid の handle を開き、作成時刻を保存する。
    /// 取得に失敗した場合は None を返し、呼び出し側は root を登録しない（fail-closed）。
    pub fn acquire(pid: u32) -> Option<Self> {
        unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                0,
                pid,
            );
            if handle.is_null() {
                return None;
            }
            let Some(creation) = read_creation(handle) else {
                CloseHandle(handle);
                return None;
            };
            Some(Self { handle, creation })
        }
    }

    #[cfg(test)]
    pub fn handle(&self) -> HANDLE {
        self.handle
    }

    pub fn creation(&self) -> u64 {
        self.creation
    }

    /// handle が有効で、指すプロセスの作成時刻が登録時と一致するか。
    /// 一致しなければ（同一秒内の再利用を含む）終了対象にしない。
    #[cfg(test)]
    pub fn verify(&self) -> bool {
        !self.handle.is_null()
            && read_creation(self.handle)
                .is_some_and(|observed| super::identity_matches(self.creation, observed))
    }

    pub fn is_alive(&self) -> bool {
        is_alive_handle(self.handle)
    }

    fn terminate_handle(&self) -> Result<(), ()> {
        terminate_handle_raw(self.handle)
    }

    /// root とその子孫を終了する。すべて handle 経由で行う。
    pub fn terminate_tree(&self, root_pid: u32) -> Result<(), ProcessError> {
        terminate_verified(self.handle, self.creation, root_pid)
    }
}

/// handle と登録時の作成時刻を検証し、root とその子孫を handle 経由で終了する。
/// taskkill などによる PID の再解決は行わない。
pub fn terminate_verified(
    handle: HANDLE,
    creation: u64,
    root_pid: u32,
) -> Result<(), ProcessError> {
    // 確認後競合: handle が無効化されていれば fail-closed で終了しない。
    if handle.is_null() {
        return Err(ProcessError::new(
            ProcessErrorKind::Io,
            "process token is no longer valid",
        ));
    }
    let Some(observed) = read_creation(handle) else {
        return Err(ProcessError::new(
            ProcessErrorKind::Io,
            "process token is no longer valid",
        ));
    };
    // 作成時刻が一致しない場合は PID が再利用された別プロセスなので終了しない。
    if !super::identity_matches(creation, observed) {
        return Ok(());
    }
    // root が既に終了していれば root_pid が再利用され得るため、子孫の列挙は行わない。
    let mut failed = false;
    if is_alive_handle(handle) {
        let mut system = System::new();
        system.refresh_processes(ProcessesToUpdate::All);
        let children = super::children_by_parent(&system);
        let (nodes, _, _) = super::collect_tree(&system, &children, root_pid);
        // 子孫を先に止める。各子孫も handle を開き、列挙時の開始時刻（秒）と handle の
        // 作成時刻が一致することを確認してから、その handle で終了する。
        for node in nodes.iter().rev().filter(|node| node.pid != root_pid) {
            let expected_secs = system
                .process(Pid::from_u32(node.pid))
                .map(|process| process.start_time());
            let Some(descendant) = WinProcessHandle::acquire(node.pid) else {
                continue; // 既に終了している
            };
            if let Some(secs) = expected_secs
                && filetime_to_epoch_secs(descendant.creation) != secs
            {
                // 列挙後に PID が再利用された別プロセスは終了しない。
                continue;
            }
            if descendant.terminate_handle().is_err() {
                failed = true;
            }
        }
    }
    // root は登録時の handle で終了する。
    if terminate_handle_raw(handle).is_err() {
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

/// テスト用: null handle の表現。
#[cfg(test)]
pub fn null_handle() -> HANDLE {
    std::ptr::null_mut()
}
