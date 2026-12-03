use protocol_types::workspace::{SearchError, SearchHit, WorkspaceSearchBackend};
#[cfg(target_family = "wasm")]
use std::sync::{atomic::Ordering, mpsc};
use std::{path::PathBuf, sync::Arc, sync::atomic::AtomicBool};
#[cfg(not(target_family = "wasm"))]
use std::{sync::atomic::Ordering, sync::mpsc, thread};

pub struct WorkspaceSearchSession {
    backend: Arc<dyn WorkspaceSearchBackend>,
    cancelled: Option<Arc<AtomicBool>>,
    receiver: Option<mpsc::Receiver<Result<Vec<SearchHit>, SearchError>>>,
    query: String,
    hits: Vec<SearchHit>,
    running: bool,
    error: Option<String>,
}

impl WorkspaceSearchSession {
    pub fn new(backend: Arc<dyn WorkspaceSearchBackend>) -> Self {
        Self {
            backend,
            cancelled: None,
            receiver: None,
            query: String::new(),
            hits: Vec::new(),
            running: false,
            error: None,
        }
    }

    pub fn start(&mut self, root: PathBuf, query: String) {
        self.cancel();
        self.query = query.clone();
        self.hits.clear();
        self.error = None;
        let cancelled = Arc::new(AtomicBool::new(false));
        let receiver =
            match self
                .backend
                .clone()
                .start_search(root.clone(), query.clone(), cancelled.clone())
            {
                Some(receiver) => receiver,
                None => {
                    #[cfg(not(target_family = "wasm"))]
                    {
                        let worker_cancelled = cancelled.clone();
                        let backend = self.backend.clone();
                        let (sender, receiver) = mpsc::channel();
                        thread::spawn(move || {
                            let result = backend.search(&root, &query, &worker_cancelled);
                            let _ = sender.send(result);
                        });
                        receiver
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        let (sender, receiver) = mpsc::channel();
                        let _ = sender.send(Err(SearchError::unsupported(
                            "この検索 backend は Web の非同期検索に対応していません",
                        )));
                        receiver
                    }
                }
            };
        self.cancelled = Some(cancelled);
        self.receiver = Some(receiver);
        self.running = true;
    }

    /// 完了通知用の receiver を UI へ渡す。渡した後は `refresh` では結果を取得しない。
    pub fn take_receiver(&mut self) -> Option<mpsc::Receiver<Result<Vec<SearchHit>, SearchError>>> {
        self.receiver.take()
    }

    pub fn cancel(&mut self) {
        if let Some(cancelled) = self.cancelled.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
        self.receiver = None;
        self.running = false;
    }

    pub fn refresh(&mut self) -> bool {
        let Some(receiver) = &self.receiver else {
            return false;
        };
        let Ok(result) = receiver.try_recv() else {
            return false;
        };
        match result {
            Ok(hits) => self.hits = hits,
            Err(error) => self.error = Some(error.to_string()),
        }
        self.receiver = None;
        self.cancelled = None;
        self.running = false;
        true
    }

    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn hits(&self) -> &[SearchHit] {
        &self.hits
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn backend(&self) -> Arc<dyn WorkspaceSearchBackend> {
        self.backend.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 同期検索を持たず、非同期開始だけを提供する backend。
    struct AsyncBackend {
        cancelled: Mutex<Option<Arc<AtomicBool>>>,
    }

    impl WorkspaceSearchBackend for AsyncBackend {
        fn search(
            &self,
            _: &std::path::Path,
            _: &str,
            _: &AtomicBool,
        ) -> Result<Vec<SearchHit>, SearchError> {
            unreachable!("async backend must use start_search")
        }

        fn start_search(
            self: Arc<Self>,
            _: PathBuf,
            _: String,
            cancelled: Arc<AtomicBool>,
        ) -> Option<mpsc::Receiver<Result<Vec<SearchHit>, SearchError>>> {
            *self.cancelled.lock().unwrap() = Some(cancelled);
            let (sender, receiver) = mpsc::channel();
            let _ = sender.send(Ok(vec![SearchHit {
                path: PathBuf::from("src/main.rs"),
                line: 1,
                utf8_column: 1,
                preview: "needle".to_owned(),
            }]));
            Some(receiver)
        }
    }

    /// 完了しない検索を開始し、キャンセルが backend へ伝わることを見る。
    struct PendingBackend {
        cancelled: Mutex<Option<Arc<AtomicBool>>>,
    }

    impl WorkspaceSearchBackend for PendingBackend {
        fn search(
            &self,
            _: &std::path::Path,
            _: &str,
            _: &AtomicBool,
        ) -> Result<Vec<SearchHit>, SearchError> {
            unreachable!("async backend must use start_search")
        }

        fn start_search(
            self: Arc<Self>,
            _: PathBuf,
            _: String,
            cancelled: Arc<AtomicBool>,
        ) -> Option<mpsc::Receiver<Result<Vec<SearchHit>, SearchError>>> {
            *self.cancelled.lock().unwrap() = Some(cancelled);
            let (_sender, receiver) = mpsc::channel();
            Some(receiver)
        }
    }

    #[test]
    fn asynchronous_backend_results_reach_the_search_session() {
        let backend = Arc::new(AsyncBackend {
            cancelled: Mutex::new(None),
        });
        let mut session = WorkspaceSearchSession::new(backend);

        session.start(PathBuf::from("root"), "needle".to_owned());

        assert!(session.refresh());
        assert_eq!(session.hits().len(), 1);
        assert_eq!(session.hits()[0].path, PathBuf::from("src/main.rs"));
        assert!(!session.is_running());
    }

    #[test]
    fn cancelling_marks_the_async_search_cancelled() {
        let backend = Arc::new(PendingBackend {
            cancelled: Mutex::new(None),
        });
        let mut session = WorkspaceSearchSession::new(backend.clone());

        session.start(PathBuf::from("root"), "needle".to_owned());
        session.cancel();

        let cancelled = backend.cancelled.lock().unwrap().clone().unwrap();
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(!session.is_running());
    }
}
