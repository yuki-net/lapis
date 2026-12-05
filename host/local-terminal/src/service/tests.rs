use std::sync::Mutex;

use protocol_types::terminal::{TerminalEvent, TerminalInput, TerminalOutput};

use super::*;
use crate::LocalTerminalHost;
use host_local_process::pty::LocalPtyService;
use protocol_types::terminal::{TerminalKey, TerminalKeyEvent, TerminalScreen};
use std::time::{Duration, Instant};

#[cfg(windows)]
fn host() -> LocalTerminalHost {
    LocalTerminalHost::with_shell(
        Arc::new(LocalPtyService::default()),
        "cmd.exe",
        vec!["/D".to_owned()],
    )
}

#[cfg(unix)]
fn host() -> LocalTerminalHost {
    LocalTerminalHost::with_shell(Arc::new(LocalPtyService::default()), "/bin/sh", Vec::new())
}

/// 配信された状態変化。接続中の全 Client が受け取る同じ列。
type Published = Arc<Mutex<Vec<TerminalOutput>>>;

fn service() -> (TerminalService, Published) {
    let published: Published = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&published);
    let service = TerminalService::new(
        host(),
        Arc::new(move |output| sink.lock().expect("published lock").push(output)),
    );
    (service, published)
}

/// 1 つの Terminal 分の配信を順に取り出す。
fn take(published: &Published, id: &TerminalId) -> Vec<TerminalEvent> {
    let mut published = published.lock().expect("published lock");
    let mut events = Vec::new();
    published.retain(|output| {
        if &output.terminal_id == id {
            events.push(output.event.clone());
            false
        } else {
            true
        }
    });
    events
}

#[cfg(windows)]
fn profile() -> Option<TerminalProfileId> {
    Some(TerminalProfileId::new("cmd"))
}

#[cfg(unix)]
fn profile() -> Option<TerminalProfileId> {
    None
}

struct Screen {
    model: TerminalScreen,
    revision: TerminalRevision,
}

impl Screen {
    fn new(columns: u16, rows: u16) -> Self {
        Self {
            model: TerminalScreen::empty(TerminalSize::new(columns, rows)),
            revision: 0,
        }
    }

    fn apply(&mut self, events: &[TerminalEvent]) {
        for event in events {
            match event {
                TerminalEvent::Delta(delta) if delta.revision == self.revision + 1 => {
                    self.model.apply_delta(delta).unwrap();
                    self.revision = delta.revision;
                }
                TerminalEvent::Snapshot(snapshot) if snapshot.revision >= self.revision => {
                    self.model = snapshot.screen.clone();
                    self.revision = snapshot.revision;
                }
                _ => {}
            }
        }
    }
}

fn wait_for(published: &Published, id: &TerminalId, screen: &mut Screen, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        screen.apply(&take(published, id));
        let text = screen.model.plain_text();
        if text.contains(needle) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "terminal output did not contain {needle:?}: {text:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// ConPTY は接続直後に端末へ問い合わせる。応答が返るまで入力は捨てられるため、
/// 最初の出力（shell の banner か prompt）を待ってから入力を送る。
fn wait_ready(published: &Published, id: &TerminalId, screen: &mut Screen) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        screen.apply(&take(published, id));
        if !screen.model.plain_text().trim().is_empty() {
            return;
        }
        assert!(Instant::now() < deadline, "terminal did not become ready");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn type_line(service: &TerminalService, caller: &str, id: &TerminalId, line: &str) {
    service
        .input(
            "workspace-1",
            caller,
            id,
            &TerminalInput::Text(line.to_owned()),
        )
        .unwrap();
    service
        .input(
            "workspace-1",
            caller,
            id,
            &TerminalInput::Key(TerminalKeyEvent {
                key: TerminalKey::Enter,
                modifiers: Default::default(),
            }),
        )
        .unwrap();
}

#[test]
fn profiles_are_platform_specific_and_reject_unknown_ids() {
    let (service, _published) = service();
    let profiles = service.profiles_for("workspace-1", Path::new(".")).unwrap();
    assert!(!profiles.profiles.is_empty());
    let default = profiles.default.as_ref().expect("default profile is set");
    assert!(
        profiles.find(default).is_some(),
        "default must be published"
    );
    #[cfg(windows)]
    assert_eq!(default.as_str(), "powershell");
    #[cfg(unix)]
    assert_eq!(default.as_str(), "login-shell");
    assert!(
        service
            .start(
                "workspace-1",
                "client-a",
                Path::new("."),
                160,
                40,
                Some(&TerminalProfileId::new("missing")),
            )
            .is_err()
    );
}

#[test]
fn output_is_pushed_without_a_read_request() {
    let (service, published) = service();
    let id = service
        .start(
            "workspace-1",
            "client-a",
            Path::new("."),
            160,
            40,
            profile().as_ref(),
        )
        .unwrap();
    assert_eq!(
        service.list("workspace-1", Path::new(".")).unwrap().len(),
        1
    );
    assert!(
        service
            .list("workspace-2", Path::new("."))
            .unwrap()
            .is_empty()
    );

    let mut screen = Screen::new(160, 40);
    wait_ready(&published, &id, &mut screen);
    type_line(&service, "client-a", &id, "echo snowfairy-terminal-service");
    wait_for(&published, &id, &mut screen, "snowfairy-terminal-service");

    service.terminate("workspace-1", "client-a", &id).unwrap();
    assert!(
        service
            .list("workspace-1", Path::new("."))
            .unwrap()
            .is_empty()
    );
    assert!(service.attach("workspace-1", &id).is_err());
}

#[test]
fn every_window_can_type_and_the_last_one_drives_the_width() {
    let (service, published) = service();
    let id = service
        .start(
            "workspace-1",
            "client-a",
            Path::new("."),
            160,
            40,
            profile().as_ref(),
        )
        .unwrap();
    let mut screen = Screen::new(160, 40);
    wait_ready(&published, &id, &mut screen);

    // 入力は接続中の全 Session が行える。
    service
        .input(
            "workspace-1",
            "client-b",
            &id,
            &TerminalInput::Text("x".to_owned()),
        )
        .unwrap();
    // 最後に入力した Session が画面サイズの優先権を得る。
    assert!(
        service
            .resize("workspace-1", "client-a", &id, 120, 30)
            .is_err()
    );
    assert!(take(&published, &id).iter().any(
        |event| matches!(event, TerminalEvent::Owner { owner: Some(owner) } if owner == "client-b")
    ));

    service
        .resize("workspace-1", "client-b", &id, 120, 30)
        .unwrap();
    let mut resized = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && !resized {
        for event in take(&published, &id) {
            if let TerminalEvent::Delta(delta) = &event
                && delta.size == TerminalSize::new(120, 30)
            {
                resized = true;
            }
            screen.apply(&[event]);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(resized, "resize must publish a delta with the new size");

    type_line(&service, "client-a", &id, "echo snowfairy-shared");
    wait_for(&published, &id, &mut screen, "snowfairy-shared");
}

#[test]
fn attach_restores_the_screen_and_later_deltas_continue_from_it() {
    let (service, published) = service();
    let id = service
        .start(
            "workspace-1",
            "client-a",
            Path::new("."),
            160,
            40,
            profile().as_ref(),
        )
        .unwrap();
    let mut first = Screen::new(160, 40);
    wait_ready(&published, &id, &mut first);
    // 切断後に復帰した Client は attach の snapshot を起点にする。
    let snapshot = service.attach("workspace-1", &id).unwrap();
    let mut second = Screen {
        model: snapshot.screen,
        revision: snapshot.revision,
    };
    type_line(&service, "client-a", &id, "echo snowfairy-restored");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let events = take(&published, &id);
        first.apply(&events);
        second.apply(&events);
        if first.model.plain_text().contains("snowfairy-restored")
            && second.model.plain_text().contains("snowfairy-restored")
        {
            break;
        }
        assert!(Instant::now() < deadline, "all sessions must see output");
        std::thread::sleep(Duration::from_millis(20));
    }
    service.release_session("client-a").unwrap();
    service.close_workspace("workspace-1").unwrap();
    assert!(
        service
            .list("workspace-1", Path::new("."))
            .unwrap()
            .is_empty()
    );
    assert!(service.attach("workspace-1", &id).is_err());
}

#[test]
fn active_terminals_are_scoped_to_their_working_directory() {
    let (service, _published) = service();
    let root = std::env::temp_dir();
    let id = service
        .start(
            "workspace-1",
            "client-a",
            &root,
            160,
            40,
            profile().as_ref(),
        )
        .unwrap();
    assert!(service.active_in(&root).unwrap());
    assert!(
        !service
            .active_in(&root.join("snowfairy-terminal-outside"))
            .unwrap()
    );
    service.terminate("workspace-1", "client-a", &id).unwrap();
    assert!(!service.active_in(&root).unwrap());
}
