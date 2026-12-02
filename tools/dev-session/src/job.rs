use std::{io, mem, ptr};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject,
        },
        Threading::GetCurrentProcess,
    },
};

pub struct SessionJob(HANDLE);
impl SessionJob {
    pub fn new() -> io::Result<Self> {
        // Jobはprocess実体を保持するため、PIDの再利用に依存しない。
        let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self(handle);
        job.set_kill_on_close(true)?;
        if unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
    fn set_kill_on_close(&self, enabled: bool) -> io::Result<()> {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { mem::zeroed() };
        if enabled {
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        if unsafe {
            SetInformationJobObject(
                self.0,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                mem::size_of_val(&info) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    pub fn disarm(self) -> io::Result<()> {
        self.set_kill_on_close(false)
    }
}
impl Drop for SessionJob {
    fn drop(&mut self) {
        // 通常終了やエラーではHostを維持し、強制停止時はOSがJobを閉じる。
        let _ = self.set_kill_on_close(false);
        unsafe {
            CloseHandle(self.0);
        }
    }
}
