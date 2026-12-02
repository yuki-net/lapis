//! Snowfairy が spawn したプロセスのローカル・レジストリ。
//!
//! OS 全体のプロセス一覧は公開しない。登録された root PID と、その PID から辿れる
//! 子孫だけをサンプリング対象にし、終了操作も同じ root 単位で受ける。
//!
//! 終了操作は PID の再解決ではなく、登録時に取得した OS のプロセストークンに対して
//! 行う。Windows はプロセス handle（作成時刻 FILETIME 付き）、Linux は pidfd を保持し、
//! トークンが指すプロセスだけを終了する。これにより、登録後・確認後から kill までの
//! PID 再利用で別プロセスを終了する競合をなくす。

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sysinfo::{Pid, ProcessesToUpdate, System};
use types::editor_core::WorkspaceId;
use types::process::{
    ProcessError, ProcessErrorKind, ProcessNode, ProcessOrigin, ProcessOwner, ProcessRegistry,
    ProcessRoot, ProcessRootId, ProcessRootSpec, ProcessSample, ProcessSnapshot, ProcessState,
};

pub mod pty;

/// 既定の計測間隔。Resource Manager の表示更新より十分細かく、OS 負荷を抑える。
pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
/// 1 root あたりの保持サンプル数（既定間隔で 60 秒分）。
pub const SAMPLE_RETENTION: usize = 60;
/// 終了した root を一覧に残す時間。状態を確認できる猶予として 60 秒。
pub const EXITED_RETENTION: Duration = Duration::from_secs(60);

/// 子孫探索の暴走を防ぐ上限。通常の Terminal / Task ツリーでは到達しない。
const MAX_TREE_NODES: usize = 512;

pub struct LocalProcessRegistry {
    inner: Arc<Mutex<RegistryState>>,
    stop: Mutex<Option<mpsc::Sender<()>>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
}

struct RegistryState {
    origin: ProcessOrigin,
    roots: BTreeMap<ProcessRootId, RootState>,
    next_root: AtomicU64,
    sample_limit: usize,
    exited_retention: Duration,
}

struct RootState {
    spec: ProcessRootSpec,
    started_at_ms: u64,
    /// 登録時に確定したプロセス開始識別子。壁時計の変更で変わらない。
    /// 確定できない root は登録しない。
    identity: u64,
    /// 登録時に取得した OS レベルの終了トークン。終了操作は必ずこのトークンに対して
    /// 行い、PID を再解決しない。
    token: Arc<ProcessToken>,
    state: ProcessState,
    exited_at: Option<Instant>,
    cpu_centipercent: u32,
    memory_bytes: u64,
    samples: VecDeque<ProcessSample>,
    nodes: Vec<ProcessNode>,
}

impl RootState {
    fn public(&self, origin: ProcessOrigin, root_id: &ProcessRootId) -> ProcessRoot {
        ProcessRoot {
            root_id: root_id.clone(),
            origin,
            kind: self.spec.kind,
            owner: self.spec.owner.clone(),
            pid: self.spec.pid,
            label: self.spec.label.clone(),
            started_at_ms: self.started_at_ms,
            state: self.state,
            cpu_centipercent: self.cpu_centipercent,
            memory_bytes: self.memory_bytes,
            samples: self.samples.iter().cloned().collect(),
            nodes: self.nodes.clone(),
            terminable: !self.spec.kind.is_self(),
        }
    }
}

/// 登録時に取得する OS レベルのプロセストークン。
///
/// PID は OS が再利用するため、終了時に PID からプロセスを解決し直すと、確認済みの
/// プロセスとは別のプロセスを終了してしまう。トークンはカーネルがプロセスオブジェクトに
/// 固定するため、保持している間は PID 再利用の影響を受けない。
enum ProcessToken {
    /// Windows: 登録時に開いたプロセス handle と作成時刻 FILETIME。
    #[cfg(windows)]
    Windows(win::WinProcessHandle),
    /// Linux: 登録時に開いた pidfd。
    #[cfg(target_os = "linux")]
    Linux(linux::PidFdToken),
    ///その他のプラットフォーム: 開始識別子のみ。確認後の PID 再利用を検出できない
    /// 残存リスクは docs/specs/architecture.md に記録する。
    #[cfg(not(any(windows, target_os = "linux")))]
    Fallback { identity: u64 },
}

impl ProcessToken {
    /// 登録時のトークンに対して root とその子孫を終了する。PID の再解決は行わない。
    #[cfg(windows)]
    fn terminate_tree(&self, pid: u32, _identity: u64) -> Result<(), ProcessError> {
        match self {
            ProcessToken::Windows(handle) => handle.terminate_tree(pid),
        }
    }

    #[cfg(target_os = "linux")]
    fn terminate_tree(&self, pid: u32, identity: u64) -> Result<(), ProcessError> {
        match self {
            ProcessToken::Linux(token) => token.terminate_tree(pid, identity),
        }
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn terminate_tree(&self, pid: u32, _identity: u64) -> Result<(), ProcessError> {
        match self {
            ProcessToken::Fallback { identity } => terminate_tree_fallback(pid, *identity),
        }
    }

    /// サンプリング時に、登録時のトークンがまだ元のプロセスを指しているかを確認する。
    #[cfg(windows)]
    fn still_owned(&self, _system: &System, _pid: u32, _identity: u64) -> bool {
        match self {
            // handle が指すプロセスの生存確認。生存中は PID が再利用されることはない。
            ProcessToken::Windows(handle) => handle.is_alive(),
        }
    }

    #[cfg(target_os = "linux")]
    fn still_owned(&self, system: &System, pid: u32, identity: u64) -> bool {
        match self {
            ProcessToken::Linux(token) => {
                token.is_alive()
                    && system.process(Pid::from_u32(pid)).and_then(identity_of) == Some(identity)
            }
        }
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn still_owned(&self, system: &System, pid: u32, identity: u64) -> bool {
        match self {
            ProcessToken::Fallback { .. } => {
                system.process(Pid::from_u32(pid)).and_then(identity_of) == Some(identity)
            }
        }
    }
}

/// 登録時の作成トークンと観測値が同一プロセスかを判定する。
///
/// トークンはプラットフォームの精度（Windows は作成 FILETIME、Linux は boot 相対の
/// starttime ticks）で保持するため、秒単位の開始時刻では区別できない同一秒内の
/// PID 再利用も検出できる。
#[cfg(any(windows, test))]
fn identity_matches(stored: u64, observed: u64) -> bool {
    stored != 0 && stored == observed
}

#[cfg(windows)]
mod win {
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
}

#[cfg(target_os = "linux")]
mod linux {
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
        pub fn terminate_tree(
            &self,
            root_pid: u32,
            root_identity: u64,
        ) -> Result<(), ProcessError> {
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
            && super::read_proc_stat(root_pid).map(|(_, ticks)| ticks) == Some(root_identity)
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
        let Some((ppid, before)) = super::read_proc_stat(pid) else {
            return true; // 既に消えている
        };
        if Some(ppid) != parent_pid {
            return true; // 親が一致しない別プロセス
        }
        let Ok(fd) = pidfd_open(pid) else {
            return true; // ESRCH: 既に消えている
        };
        let verified = super::read_proc_stat(pid) == Some((ppid, before));
        let result = if verified {
            pidfd_send_signal(fd, libc::SIGKILL).is_ok()
        } else {
            // pidfd_open までに PID が再利用されていた。別プロセスは終了しない。
            true
        };
        unsafe { libc::close(fd) };
        result
    }
}

impl LocalProcessRegistry {
    pub fn new(origin: ProcessOrigin) -> Arc<Self> {
        Self::with_settings(origin, SAMPLE_INTERVAL, SAMPLE_RETENTION, EXITED_RETENTION)
    }

    /// テストや短寿命の Host で計測間隔を変える。
    pub fn with_interval(origin: ProcessOrigin, interval: Duration) -> Arc<Self> {
        Self::with_settings(origin, interval, SAMPLE_RETENTION, EXITED_RETENTION)
    }

    pub fn with_settings(
        origin: ProcessOrigin,
        interval: Duration,
        sample_limit: usize,
        exited_retention: Duration,
    ) -> Arc<Self> {
        let interval = interval.max(Duration::from_millis(10));
        let state = Arc::new(Mutex::new(RegistryState {
            origin,
            roots: BTreeMap::new(),
            next_root: AtomicU64::new(1),
            sample_limit: sample_limit.max(1),
            exited_retention,
        }));
        let registry = Arc::new(Self {
            inner: state,
            stop: Mutex::new(None),
            worker: Mutex::new(None),
        });
        registry
            .register(ProcessRootSpec {
                workspace: None,
                kind: match origin {
                    ProcessOrigin::Host => types::process::ProcessKind::Host,
                    ProcessOrigin::Desktop => types::process::ProcessKind::Desktop,
                },
                owner: ProcessOwner::new(
                    match origin {
                        ProcessOrigin::Host => types::process::ProcessKind::Host,
                        ProcessOrigin::Desktop => types::process::ProcessKind::Desktop,
                    },
                    None,
                ),
                pid: std::process::id(),
                label: match origin {
                    ProcessOrigin::Host => "Host".to_owned(),
                    ProcessOrigin::Desktop => "Desktop".to_owned(),
                },
            })
            // 自身のトークンを取得できない環境でも Host / Desktop の起動を止めない。
            // 自身の root は終了対象にしないため、未登録でも安全側に倒れる。
            .ok();

        let (stop, receiver) = mpsc::channel();
        let sampler_state = registry.inner.clone();
        let worker = thread::Builder::new()
            .name("lapis-process-sampler".to_owned())
            .spawn(move || {
                let mut system = System::new();
                while let Err(mpsc::RecvTimeoutError::Timeout) = receiver.recv_timeout(interval) {
                    sample(&sampler_state, &mut system);
                }
            })
            .ok();
        if let Ok(mut slot) = registry.stop.lock() {
            *slot = Some(stop);
        }
        if let Ok(mut slot) = registry.worker.lock() {
            *slot = worker;
        }
        registry
    }
}

impl Drop for LocalProcessRegistry {
    fn drop(&mut self) {
        if let Ok(stop) = self.stop.get_mut()
            && let Some(stop) = stop.take()
        {
            let _ = stop.send(());
        }
        if let Ok(worker) = self.worker.get_mut()
            && let Some(worker) = worker.take()
        {
            let _ = worker.join();
        }
    }
}

impl ProcessRegistry for LocalProcessRegistry {
    fn origin(&self) -> ProcessOrigin {
        self.inner
            .lock()
            .map(|state| state.origin)
            .unwrap_or(ProcessOrigin::Host)
    }

    fn register(&self, spec: ProcessRootSpec) -> Result<ProcessRootId, ProcessError> {
        if spec.pid == 0 {
            return Err(ProcessError::new(
                ProcessErrorKind::Io,
                "process pid must be greater than zero",
            ));
        }
        // 最初のサンプル前でも PID 再利用を判定できるよう、登録時に OS のトークンと
        // 開始識別子を確定する。トークンを取得できない root（登録前に消えた PID など）は
        // 所有対象にしない（別プロセスを誤って管理・終了しないため fail-closed）。
        let (token, identity, started_at_secs) =
            acquire_process_token(spec.pid).ok_or_else(|| {
                ProcessError::new(
                    ProcessErrorKind::Io,
                    "process identity could not be verified",
                )
            })?;
        // 表示用の開始時刻。取得できない場合は登録時刻で代用する。
        let started_at_ms = if started_at_secs > 0 {
            started_at_secs.saturating_mul(1_000)
        } else {
            now_ms()
        };
        let mut state = self
            .inner
            .lock()
            .map_err(|_| ProcessError::new(ProcessErrorKind::Io, "process registry unavailable"))?;
        let sequence = state.next_root.fetch_add(1, Ordering::Relaxed);
        let root_id = ProcessRootId::try_new(format!(
            "process-{}-{}-{sequence}",
            std::process::id(),
            spec.pid
        ))
        .map_err(|_| ProcessError::new(ProcessErrorKind::Io, "process root id overflow"))?;
        state.roots.insert(
            root_id.clone(),
            RootState {
                spec,
                started_at_ms,
                identity,
                token,
                state: ProcessState::Running,
                exited_at: None,
                cpu_centipercent: 0,
                memory_bytes: 0,
                samples: VecDeque::new(),
                nodes: Vec::new(),
            },
        );
        Ok(root_id)
    }

    fn unregister(&self, root_id: &ProcessRootId) {
        if let Ok(mut state) = self.inner.lock() {
            state.roots.remove(root_id);
        }
    }

    fn snapshot(&self, workspace: Option<&WorkspaceId>) -> ProcessSnapshot {
        let Ok(state) = self.inner.lock() else {
            return ProcessSnapshot::default();
        };
        let roots = state
            .roots
            .iter()
            .filter(|(_, root)| {
                root.spec.workspace.is_none()
                    || workspace
                        .is_some_and(|workspace| root.spec.workspace.as_ref() == Some(workspace))
            })
            .map(|(root_id, root)| root.public(state.origin, root_id))
            .collect();
        ProcessSnapshot {
            sampled_at_ms: now_ms(),
            roots,
        }
    }

    fn terminate(
        &self,
        workspace: Option<&WorkspaceId>,
        root_id: &ProcessRootId,
    ) -> Result<(), ProcessError> {
        let (pid, identity, token) = {
            let state = self.inner.lock().map_err(|_| {
                ProcessError::new(ProcessErrorKind::Io, "process registry unavailable")
            })?;
            let root = state.roots.get(root_id).ok_or_else(|| {
                ProcessError::new(ProcessErrorKind::NotFound, "process root was not found")
            })?;
            if root.spec.kind.is_self() {
                return Err(ProcessError::new(
                    ProcessErrorKind::NotOwned,
                    "Host and Desktop processes cannot be terminated here",
                ));
            }
            if root.spec.workspace.as_ref() != workspace {
                return Err(ProcessError::new(
                    ProcessErrorKind::NotOwned,
                    "process root belongs to another workspace",
                ));
            }
            if root.state == ProcessState::Exited {
                return Ok(());
            }
            (root.spec.pid, root.identity, Arc::clone(&root.token))
        };
        // 終了は登録時のトークンに対してだけ行う。PID の再解決はしない。
        token.terminate_tree(pid, identity)?;
        if let Ok(mut state) = self.inner.lock()
            && let Some(root) = state.roots.get_mut(root_id)
        {
            root.state = ProcessState::Exited;
            root.cpu_centipercent = 0;
            root.memory_bytes = 0;
            root.exited_at.get_or_insert_with(Instant::now);
        }
        Ok(())
    }
}

fn sample(state: &Mutex<RegistryState>, system: &mut System) {
    system.refresh_processes(ProcessesToUpdate::All);
    let Ok(mut state) = state.lock() else {
        return;
    };
    let now = now_ms();
    let sample_limit = state.sample_limit;
    let children = children_by_parent(system);
    let mut remove = Vec::new();
    for root in state.roots.values_mut() {
        // 登録時のトークンがまだ元のプロセスを指しているかを確認する。
        // トークンが無効化された、または PID が再利用された別プロセスなら所有を外す。
        if !root.token.still_owned(system, root.spec.pid, root.identity) {
            mark_exited(root);
            continue;
        }
        if system.process(Pid::from_u32(root.spec.pid)).is_none() {
            mark_exited(root);
            continue;
        }
        let (nodes, cpu_centipercent, memory_bytes) =
            collect_tree(system, &children, root.spec.pid);
        if nodes.is_empty() {
            mark_exited(root);
            continue;
        }
        root.state = ProcessState::Running;
        root.exited_at = None;
        root.cpu_centipercent = cpu_centipercent;
        root.memory_bytes = memory_bytes;
        root.nodes = nodes;
        root.samples.push_back(ProcessSample {
            at_ms: now,
            cpu_centipercent,
            memory_bytes,
        });
        while root.samples.len() > sample_limit {
            root.samples.pop_front();
        }
    }
    for (root_id, root) in &state.roots {
        if root.state == ProcessState::Exited
            && root
                .exited_at
                .is_some_and(|at| at.elapsed() >= state.exited_retention)
            && !root.spec.kind.is_self()
        {
            remove.push(root_id.clone());
        }
    }
    for root_id in remove {
        state.roots.remove(&root_id);
    }
}

fn mark_exited(root: &mut RootState) {
    root.state = ProcessState::Exited;
    root.exited_at.get_or_insert_with(Instant::now);
    root.cpu_centipercent = 0;
    root.memory_bytes = 0;
}

fn children_by_parent(system: &System) -> HashMap<u32, Vec<u32>> {
    let mut children = HashMap::<u32, Vec<u32>>::new();
    for process in system.processes().values() {
        if let Some(parent) = process.parent() {
            children
                .entry(parent.as_u32())
                .or_default()
                .push(process.pid().as_u32());
        }
    }
    children
}

fn collect_tree(
    system: &System,
    children: &HashMap<u32, Vec<u32>>,
    root_pid: u32,
) -> (Vec<ProcessNode>, u32, u64) {
    let mut nodes = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = VecDeque::from([(root_pid, 0_u16, None)]);
    let mut cpu_centipercent = 0_u32;
    let mut memory: u64 = 0;
    while let Some((pid, depth, parent_pid)) = pending.pop_front() {
        if nodes.len() >= MAX_TREE_NODES || !seen.insert(pid) {
            continue;
        }
        let Some(process) = system.process(Pid::from_u32(pid)) else {
            continue;
        };
        let process_cpu = (process.cpu_usage() * 100.0).round() as u32;
        let process_memory = process.memory();
        cpu_centipercent = cpu_centipercent.saturating_add(process_cpu);
        memory = memory.saturating_add(process_memory);
        nodes.push(ProcessNode {
            pid,
            parent_pid,
            name: process.name().to_string_lossy().into_owned(),
            depth,
            cpu_centipercent: process_cpu,
            memory_bytes: process_memory,
            started_at_ms: process.start_time().saturating_mul(1_000),
        });
        if let Some(children) = children.get(&pid) {
            for child in children {
                pending.push_back((*child, depth.saturating_add(1), Some(pid)));
            }
        }
    }
    nodes.sort_by_key(|node| (node.depth, node.pid));
    (nodes, cpu_centipercent, memory)
}

/// 登録時に OS のプロセストークンと開始識別子・表示用開始時刻（epoch 秒）を取得する。
/// 取得できない場合は None。呼び出し側は root を登録しない（fail-closed）。
fn acquire_process_token(pid: u32) -> Option<(Arc<ProcessToken>, u64, u64)> {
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
fn terminate_tree_fallback(pid: u32, identity: u64) -> Result<(), ProcessError> {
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

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

/// 取得済みの `sysinfo` プロセスから、時計変更の影響を受けない開始識別子を組み立てる。
#[cfg(target_os = "linux")]
fn identity_of(process: &sysinfo::Process) -> Option<u64> {
    let pid = process.pid().as_u32();
    read_proc_stat(pid).map(|(_, starttime)| starttime)
}

/// macOS / FreeBSD の作成時刻は OS が絶対時刻で記録し、壁時計の変更では変わらない。
#[cfg(not(any(windows, target_os = "linux")))]
fn identity_of(process: &sysinfo::Process) -> Option<u64> {
    Some(process.start_time()).filter(|started| *started > 0)
}

/// `/proc/<pid>/stat` を読み、(ppid, starttime ticks) を返す。
#[cfg(target_os = "linux")]
fn read_proc_stat(pid: u32) -> Option<(u32, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat(&stat)
}

/// `/proc/<pid>/stat` の文字列から (ppid, starttime) を取り出す。
/// 2 番目の comm は空白や ')' を含み得るため、最後の ')' 以降を項目として扱う。
#[cfg(target_os = "linux")]
fn parse_proc_stat(stat: &str) -> Option<(u32, u64)> {
    let fields = &stat[stat.rfind(')')? + 1..];
    let mut fields = fields.split_whitespace();
    let _state = fields.next()?; // 3 番目
    let ppid: u32 = fields.next()?.parse().ok()?; // 4 番目
    let starttime: u64 = fields.nth(17)?.parse().ok()?; // 22 番目
    Some((ppid, starttime))
}

/// `/proc/<pid>/stat` から 22 番目（starttime、起動からの clock ticks）を取り出す。
#[cfg(all(target_os = "linux", test))]
fn parse_starttime_ticks(stat: &str) -> Option<u64> {
    parse_proc_stat(stat).map(|(_, starttime)| starttime)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Command, time::Instant};
    use types::process::ProcessKind;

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
        let stat =
            "1234 (sleep 30) S 1 1234 1234 0 -1 4194560 100 0 0 0 0 0 0 0 20 0 1 0 98765 0 0";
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
}
