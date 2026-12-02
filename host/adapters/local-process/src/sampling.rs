use super::*;
use sysinfo::{Pid, ProcessesToUpdate, System};

pub(super) fn sample(state: &Mutex<RegistryState>, system: &mut System) {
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

/// 取得済みの `sysinfo` プロセスから、時計変更の影響を受けない開始識別子を組み立てる。
#[cfg(target_os = "linux")]
pub(super) fn identity_of(process: &sysinfo::Process) -> Option<u64> {
    let pid = process.pid().as_u32();
    read_proc_stat(pid).map(|(_, starttime)| starttime)
}

/// macOS / FreeBSD の作成時刻は OS が絶対時刻で記録し、壁時計の変更では変わらない。
#[cfg(not(any(windows, target_os = "linux")))]
pub(super) fn identity_of(process: &sysinfo::Process) -> Option<u64> {
    Some(process.start_time()).filter(|started| *started > 0)
}

/// `/proc/<pid>/stat` を読み、(ppid, starttime ticks) を返す。
#[cfg(target_os = "linux")]
pub(super) fn read_proc_stat(pid: u32) -> Option<(u32, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_proc_stat(&stat)
}

/// `/proc/<pid>/stat` の文字列から (ppid, starttime) を取り出す。
/// 2 番目の comm は空白や ')' を含み得るため、最後の ')' 以降を項目として扱う。
#[cfg(target_os = "linux")]
pub(super) fn parse_proc_stat(stat: &str) -> Option<(u32, u64)> {
    let fields = &stat[stat.rfind(')')? + 1..];
    let mut fields = fields.split_whitespace();
    let _state = fields.next()?; // 3 番目
    let ppid: u32 = fields.next()?.parse().ok()?; // 4 番目
    let starttime: u64 = fields.nth(17)?.parse().ok()?; // 22 番目
    Some((ppid, starttime))
}

/// `/proc/<pid>/stat` から 22 番目（starttime、起動からの clock ticks）を取り出す。
#[cfg(all(target_os = "linux", test))]
pub(super) fn parse_starttime_ticks(stat: &str) -> Option<u64> {
    parse_proc_stat(stat).map(|(_, starttime)| starttime)
}
