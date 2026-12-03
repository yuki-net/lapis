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

use protocol_types::editor_core::WorkspaceId;
use protocol_types::process::{
    ProcessError, ProcessErrorKind, ProcessNode, ProcessOrigin, ProcessOwner, ProcessRegistry,
    ProcessRoot, ProcessRootId, ProcessRootSpec, ProcessSample, ProcessSnapshot, ProcessState,
};
use sysinfo::{Pid, System};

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
mod win;

#[cfg(target_os = "linux")]
mod linux;

mod sampling;
mod terminate;
#[cfg(test)]
mod tests;

#[cfg(not(windows))]
use sampling::identity_of;
use sampling::sample;
use terminate::acquire_process_token;
#[cfg(not(any(windows, target_os = "linux")))]
use terminate::terminate_tree_fallback;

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
                    ProcessOrigin::Host => protocol_types::process::ProcessKind::Host,
                    ProcessOrigin::Desktop => protocol_types::process::ProcessKind::Desktop,
                },
                owner: ProcessOwner::new(
                    match origin {
                        ProcessOrigin::Host => protocol_types::process::ProcessKind::Host,
                        ProcessOrigin::Desktop => protocol_types::process::ProcessKind::Desktop,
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
            .name("snowfairy-process-sampler".to_owned())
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

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}
