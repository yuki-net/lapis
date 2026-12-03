//! Host 所有の汎用 PTY。生の出力 bytes を上限付き履歴に保持する。

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use portable_pty::{Child, MasterPty};
use protocol_types::process::pty::{
    PtyAttachmentId, PtyError, PtyExit, PtyOutput, PtyOwnerId, PtySessionId, PtySize,
};

const MAX_SESSIONS: usize = 64;
const OUTPUT_CAPACITY: usize = 1024 * 1024;
const MAX_TRANSFER: usize = 64 * 1024;
/// 1 session の PTY が確保する画面の上限。UI 固有の寸法には依存しない。
const MAX_PTY_CELLS: u32 = 256 * 1024;

fn valid_size(size: PtySize) -> bool {
    size.columns > 0
        && size.rows > 0
        && u32::from(size.columns) * u32::from(size.rows) <= MAX_PTY_CELLS
}

/// PTY と子プロセスは Host が保持し、接続の detach では終了しない。
pub struct LocalPtyService {
    count: AtomicUsize,
    sessions: Mutex<BTreeMap<PtySessionId, Arc<Session>>>,
}

struct Session {
    owner: PtyOwnerId,
    cwd: PathBuf,
    process: Mutex<Process>,
    output: Arc<(Mutex<Output>, Condvar)>,
    input: mpsc::SyncSender<Vec<u8>>,
    attachments: Mutex<BTreeSet<PtyAttachmentId>>,
}

struct Process {
    master: Option<Box<dyn MasterPty + Send>>,
    child: Box<dyn Child + Send + Sync>,
    exit: Option<PtyExit>,
}

#[derive(Default)]
struct Output {
    bytes: VecDeque<u8>,
    first: u64,
    next: u64,
    done: bool,
    error: Option<String>,
    write_error: Option<String>,
}

impl Output {
    fn append(&mut self, data: &[u8], capacity: usize) {
        for &byte in data {
            if self.bytes.len() == capacity {
                self.bytes.pop_front();
                self.first += 1;
            }
            self.bytes.push_back(byte);
            self.next += 1;
        }
    }

    fn read(&self, from: u64, limit: usize) -> Result<PtyOutput, PtyError> {
        if from > self.next || limit == 0 || limit > MAX_TRANSFER {
            return Err(PtyError("invalid PTY output offset or limit".into()));
        }
        let start = from.max(self.first);
        let count = ((self.next - start) as usize).min(limit);
        let bytes = self
            .bytes
            .iter()
            .skip((start - self.first) as usize)
            .take(count)
            .copied()
            .collect();
        Ok(PtyOutput {
            bytes,
            next: start + count as u64,
            lost_before: (from < self.first).then_some(self.first),
            exited: None,
            read_error: self.error.clone(),
            write_error: self.write_error.clone(),
        })
    }
}

impl Default for LocalPtyService {
    fn default() -> Self {
        Self {
            count: AtomicUsize::new(0),
            sessions: Mutex::new(BTreeMap::new()),
        }
    }
}

fn error(error: impl std::fmt::Display) -> PtyError {
    PtyError(error.to_string())
}

impl LocalPtyService {
    /// 稼働中の PTY が指定されたディレクトリ以下を使用しているかを返す。
    pub fn active_in(&self, root: &Path) -> Result<bool, PtyError> {
        let sessions = self.sessions.lock().map_err(error)?;
        for session in sessions
            .values()
            .filter(|session| session.cwd.starts_with(root))
        {
            if session
                .process
                .lock()
                .map_err(error)?
                .refresh_exit()?
                .is_none()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// 所有者が保持するセッション数。終了済みでも回収されるまでは含む。
    pub fn session_count(&self, owner: &PtyOwnerId) -> Result<usize, PtyError> {
        let sessions = self.sessions.lock().map_err(error)?;
        Ok(sessions
            .values()
            .filter(|session| &session.owner == owner)
            .count())
    }

    /// 拡張の停止時に、その拡張が所有する PTY をまとめて回収する。
    pub fn close_owner(&self, owner: &PtyOwnerId) -> Result<(), PtyError> {
        let mut sessions = self.sessions.lock().map_err(error)?;
        let ids: Vec<_> = sessions
            .iter()
            .filter(|(_, session)| &session.owner == owner)
            .map(|(id, _)| id.clone())
            .collect();
        let mut first_error = None;
        let mut removed = 0;
        for id in ids {
            let session = sessions.get(&id).expect("session collected under lock");
            // 待機中の read が参照を持っていてもプロセスを停止する。
            let result = (|| -> Result<(), PtyError> {
                session.attachments.lock().map_err(error)?.clear();
                session.output.1.notify_all();
                let mut process = session.process.lock().map_err(error)?;
                process.terminate_tree()?;
                Ok(())
            })();
            match result {
                Ok(()) => {
                    sessions.remove(&id);
                    removed += 1;
                }
                Err(problem) => {
                    first_error.get_or_insert(problem);
                }
            }
        }
        self.count.fetch_sub(removed, Ordering::AcqRel);
        first_error.map_or(Ok(()), Err)
    }

    fn session(&self, owner: &PtyOwnerId, id: &PtySessionId) -> Result<Arc<Session>, PtyError> {
        self.sessions
            .lock()
            .map_err(error)?
            .get(id)
            .filter(|session| &session.owner == owner)
            .cloned()
            .ok_or_else(|| PtyError("PTY session not found".into()))
    }
}

impl Session {
    fn require_attachment(
        &self,
        attachment: &PtyAttachmentId,
    ) -> Result<MutexGuard<'_, BTreeSet<PtyAttachmentId>>, PtyError> {
        let attachments = self.attachments.lock().map_err(error)?;
        if attachments.contains(attachment) {
            Ok(attachments)
        } else {
            Err(PtyError("PTY session is not attached".into()))
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.exit.is_none() {
            let _ = self.child.kill();
        }
        if let Some(master) = self.master.take() {
            let _ = drop_in_background(master);
        }
    }
}

/// ConPTY の master は、接続中の端末が終了するまで破棄が待つことがある。
/// dispatch や session lock を保持したまま破棄せず、終了処理だけを分離する。
fn drop_in_background<T: Send + 'static>(value: T) -> std::io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("snowfairy-pty-master-close".into())
        .spawn(move || drop(value))
}

impl Process {
    fn refresh_exit(&mut self) -> Result<Option<PtyExit>, PtyError> {
        if self.exit.is_none() {
            self.exit = self.child.try_wait().map_err(error)?.map(|status| PtyExit {
                code: i32::try_from(status.exit_code()).ok(),
            });
            if self.exit.is_some() {
                // Windows ConPTY は master を閉じるまで出力が EOF にならない。
                // 出力 mutex は保持せず、reader が残りの bytes を読み切れるようにする。
                if let Some(master) = self.master.take() {
                    let _ = drop_in_background(master);
                }
            }
        }
        Ok(self.exit)
    }

    fn terminate_tree(&mut self) -> Result<(), PtyError> {
        if self.refresh_exit()?.is_some() {
            return Ok(());
        }
        // ClosePseudoConsole は子プロセスの離脱を待つため、先に master を閉じると
        // kill より先に停止し得る。先に停止要求を出し、終了確認で master を解放する。
        if let Err(problem) = self.child.kill()
            && self.refresh_exit()?.is_none()
        {
            return Err(error(problem));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(exit) = self.refresh_exit()? {
                self.exit = Some(exit);
                break;
            }
            if std::time::Instant::now() >= deadline {
                return Err(PtyError(
                    "PTY process did not exit after termination".into(),
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Ok(())
    }
}

struct Reservation<'a> {
    count: &'a AtomicUsize,
    committed: bool,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if !self.committed {
            self.count.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

mod service;
#[cfg(test)]
mod tests;
