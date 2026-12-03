use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;

use protocol_types::editor_core::WorkspaceId;
use protocol_types::workbench::{
    SessionViewConnection, SessionViewEvent, SessionViewEvents, SessionViewSnapshot, WorkspaceView,
};

use super::SessionViewWatch;

/// Workspace 単位の購読 session。Workspace を閉じるまで 1 つだけ持つ。
pub struct SessionViewSession {
    inner: Arc<Inner>,
}

struct Inner {
    connection: Arc<dyn SessionViewConnection>,
    workspace: WorkspaceId,
    watch: SessionViewWatch,
    stopped: AtomicBool,
    /// 適用済み、または自分が受理させた revision。これ以下は再適用しない。
    applied: AtomicU64,
    /// 自分の更新の受理 revision を確定するまで、event の適用を待たせる。
    ///
    /// Host は自分の更新の echo を、更新の応答より先に配ることがある。待たせないと
    /// echo が先に適用され、自分の watch に自分の更新が戻って再送ループになる。
    update_gate: Mutex<()>,
}

impl SessionViewSession {
    /// 購読を開始し、snapshot を watch へ載せる。
    ///
    /// 先に event の受け口を作ってから snapshot を取ることで、購読開始と
    /// snapshot 取得の間の更新を取りこぼさない。
    pub fn start(
        connection: Arc<dyn SessionViewConnection>,
        workspace: WorkspaceId,
        watch: SessionViewWatch,
    ) -> Result<Self, String> {
        let events = connection.events(&workspace)?;
        let snapshot = connection.subscribe(&workspace)?;
        let inner = Arc::new(Inner {
            connection,
            workspace,
            watch,
            stopped: AtomicBool::new(false),
            applied: AtomicU64::new(0),
            update_gate: Mutex::new(()),
        });
        inner.apply_snapshot(&snapshot);
        let worker = inner.clone();
        std::thread::spawn(move || run_events(worker, events));
        Ok(Self { inner })
    }

    pub fn workspace(&self) -> &WorkspaceId {
        &self.inner.workspace
    }

    /// 自分の view を送る。受理した revision を適用済みとして扱い、
    /// 同じ値が event で返ってきても再度適用しない。
    pub fn publish(&self, view: WorkspaceView) -> Result<u64, String> {
        // echo の適用と受理 revision の確定を排他し、自分の更新が自分の watch へ
        // 戻らないようにする。
        let _gate = lock(&self.inner.update_gate);
        let revision = self.inner.connection.update(&self.inner.workspace, view)?;
        self.inner.applied.fetch_max(revision, Ordering::AcqRel);
        Ok(revision)
    }

    /// スリープ復帰などで snapshot を取り直して再同期する。
    pub fn resync(&self) -> Result<u64, String> {
        let snapshot = self.inner.connection.subscribe(&self.inner.workspace)?;
        self.inner.apply_snapshot(&snapshot);
        Ok(self.inner.applied.load(Ordering::Acquire))
    }

    /// 購読を終了する。以後の delta は Host から届かない。
    pub fn close(&self) {
        if self.inner.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Err(error) = self.inner.connection.unsubscribe(&self.inner.workspace) {
            eprintln!("Workspace view の購読解除に失敗しました: {error}");
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

/// 毒された lock でも中身を読めるようにし、view の共有を止めない。
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn publish_snapshot(inner: &Inner, snapshot: &SessionViewSnapshot) {
    if let Some(view) = &snapshot.view {
        inner
            .watch
            .publish(inner.workspace.clone(), snapshot.revision, view.clone());
    } else {
        // まだ誰も共有していない Workspace でも、参加は完了している。
        // ここで同期済みにしないと、最初のタブ構成を共有できない。
        inner.watch.mark_synced(inner.workspace.clone());
    }
}

fn run_events(inner: Arc<Inner>, mut events: Box<dyn SessionViewEvents>) {
    let mut backoff = Duration::from_secs(1);
    loop {
        let broken = loop {
            if inner.stopped.load(Ordering::Acquire) {
                return;
            }
            // 購読解除を速やかに反映するため、待機は短く区切る。event は購読中だけ
            // 届くが、Host 側の解除とこの thread の停止は非同期にずれる。
            match events.next(Duration::from_secs(1)) {
                Ok(Some(event)) => {
                    // close 後は、配信境界の遅れで届いた event も適用しない。
                    if !inner.stopped.load(Ordering::Acquire) {
                        inner.apply_event(event);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    if !inner.stopped.load(Ordering::Acquire) {
                        eprintln!("Workspace view の購読が切断されました: {error}");
                    }
                    break true;
                }
            }
        };
        if !broken {
            continue;
        }
        // 切断後は snapshot で再同期し、購読を張り直す。待機はこの thread 内だけ。
        match inner.connection.events(&inner.workspace) {
            Ok(replacement) => {
                events = replacement;
                backoff = Duration::from_secs(1);
                if let Err(error) = inner.resubscribe() {
                    eprintln!("Workspace view を再取得できません: {error}");
                }
            }
            Err(error) => {
                eprintln!("Workspace view の購読を再開できません: {error}");
                if !sleep_unless_stopped(&inner, backoff) {
                    return;
                }
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        }
    }
}

impl Inner {
    fn apply_event(&self, event: SessionViewEvent) {
        // 自分の更新の echo は受理 revision の確定より先に届き得る。確定前に適用すると
        // 自分の watch へ自分の更新が戻るため、確定まで待たせる。
        let _gate = lock(&self.update_gate);
        // gate を待つ間に close が完了していれば、終了済みの購読から watch を更新しない。
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        if event.revision <= self.applied.load(Ordering::Acquire) {
            return;
        }
        self.applied.store(event.revision, Ordering::Release);
        // 権限で伏せられた event は内容を持たないため適用しない。
        if let Some(view) = event.view {
            self.watch
                .publish(self.workspace.clone(), event.revision, view);
        }
    }

    fn resubscribe(&self) -> Result<(), String> {
        // 購読が切れた時点で event 系列が再開し得る（Host 再起動）。取り直した snapshot は
        // 正本なので、以前に適用した revision で捨てずに適用する。
        {
            let _gate = lock(&self.update_gate);
            self.applied.store(0, Ordering::Release);
        }
        let snapshot = self.connection.subscribe(&self.workspace)?;
        self.apply_snapshot(&snapshot);
        Ok(())
    }

    /// snapshot を watch へ反映する。event の適用と同じ gate で直列化し、
    /// 適用済みより古い snapshot で表示を巻き戻さない。
    fn apply_snapshot(&self, snapshot: &SessionViewSnapshot) {
        let _gate = lock(&self.update_gate);
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        if snapshot.revision < self.applied.load(Ordering::Acquire) {
            return;
        }
        self.applied.fetch_max(snapshot.revision, Ordering::AcqRel);
        publish_snapshot(self, snapshot);
    }
}

fn sleep_unless_stopped(inner: &Inner, duration: Duration) -> bool {
    let step = Duration::from_millis(100);
    let mut slept = Duration::ZERO;
    while slept < duration {
        if inner.stopped.load(Ordering::Acquire) {
            return false;
        }
        std::thread::sleep(step);
        slept += step;
    }
    !inner.stopped.load(Ordering::Acquire)
}
