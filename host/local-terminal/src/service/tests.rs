use protocol_types::terminal::{TerminalEvent, TerminalInput};

use super::*;
use crate::LocalTerminalHost;
use host_local_process::pty::LocalPtyService;
use protocol_types::terminal::{TerminalKey, TerminalKeyEvent, TerminalScreen};
use std::time::{Duration, Instant};

fn service() -> TerminalService {
    #[cfg(windows)]
    let host = LocalTerminalHost::with_shell(
        Arc::new(LocalPtyService::default()),
        "cmd.exe",
        vec!["/D".to_owned()],
    );
    #[cfg(unix)]
    let host =
        LocalTerminalHost::with_shell(Arc::new(LocalPtyService::default()), "/bin/sh", Vec::new());
    TerminalService::new(host)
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

    fn apply(&mut self, events: Vec<TerminalEvent>) {
        for event in events {
            match event {
                TerminalEvent::Delta(delta) if delta.revision == self.revision + 1 => {
                    self.model.apply_delta(&delta).unwrap();
                    self.revision = delta.revision;
                }
                TerminalEvent::Snapshot(snapshot) if snapshot.revision >= self.revision => {
                    self.model = snapshot.screen;
                    self.revision = snapshot.revision;
                }
                _ => {}
            }
        }
    }
}

fn wait_for(
    service: &TerminalService,
    caller: &str,
    id: &TerminalId,
    screen: &mut Screen,
    needle: &str,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        screen.apply(service.poll("workspace-1", caller, id).unwrap());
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
fn wait_ready(service: &TerminalService, caller: &str, id: &TerminalId, screen: &mut Screen) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        screen.apply(service.poll("workspace-1", caller, id).unwrap());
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
    let service = service();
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
fn sessions_start_accept_input_poll_resize_and_terminate() {
    let service = service();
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
    wait_ready(&service, "client-a", &id, &mut screen);
    type_line(&service, "client-a", &id, "echo snowfairy-terminal-service");
    wait_for(
        &service,
        "client-a",
        &id,
        &mut screen,
        "snowfairy-terminal-service",
    );

    // 操作権は claim で移り、release で戻る。所有者以外の入力は拒否する。
    service.claim("workspace-1", "client-b", &id).unwrap();
    assert!(
        service
            .input(
                "workspace-1",
                "client-a",
                &id,
                &TerminalInput::Text("x".to_owned())
            )
            .is_err()
    );
    assert!(service.release("workspace-1", "client-a", &id).is_err());
    service.release("workspace-1", "client-b", &id).unwrap();

    service
        .resize("workspace-1", "client-a", &id, 120, 30)
        .unwrap();
    let mut resized = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && !resized {
        for event in service.poll("workspace-1", "client-a", &id).unwrap() {
            if let TerminalEvent::Delta(delta) = &event
                && delta.size == TerminalSize::new(120, 30)
            {
                resized = true;
            }
            screen.apply(vec![event]);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(resized, "resize must publish a delta with the new size");

    type_line(&service, "client-a", &id, "echo snowfairy-owned");
    wait_for(&service, "client-a", &id, &mut screen, "snowfairy-owned");

    service.terminate("workspace-1", "client-a", &id).unwrap();
    assert!(
        service
            .list("workspace-1", Path::new("."))
            .unwrap()
            .is_empty()
    );
    assert!(service.poll("workspace-1", "client-a", &id).is_err());
}

#[test]
fn every_reader_receives_the_new_session_deltas() {
    let service = service();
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
    wait_ready(&service, "client-a", &id, &mut first);
    // 後から接続した reader は attach の snapshot を起点にする。
    let snapshot = service.attach("workspace-1", "client-b", &id).unwrap();
    let mut second = Screen {
        model: snapshot.screen,
        revision: snapshot.revision,
    };
    type_line(&service, "client-a", &id, "echo snowfairy-shared");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        first.apply(service.poll("workspace-1", "client-a", &id).unwrap());
        second.apply(service.poll("workspace-1", "client-b", &id).unwrap());
        if first.model.plain_text().contains("snowfairy-shared")
            && second.model.plain_text().contains("snowfairy-shared")
        {
            break;
        }
        assert!(Instant::now() < deadline, "both readers must see output");
        std::thread::sleep(Duration::from_millis(20));
    }
    service.release_session("client-a").unwrap();
    service.release_session("client-b").unwrap();
    // Workspace の破棄では Terminal も終了する。
    service.close_workspace("workspace-1").unwrap();
    assert!(
        service
            .list("workspace-1", Path::new("."))
            .unwrap()
            .is_empty()
    );
    assert!(service.poll("workspace-1", "client-a", &id).is_err());
}

#[test]
fn active_terminals_are_scoped_to_their_working_directory() {
    let service = service();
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
