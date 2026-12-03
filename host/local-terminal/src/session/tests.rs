use super::legacy::TerminalLogic;
use protocol_types::terminal_session_api::v1;

use super::*;
use std::{cell::RefCell, rc::Rc};

#[test]
fn profiles_resolve_only_ids_that_the_host_published() {
    let profiles = TerminalProfiles::new(
        vec![
            TerminalProfile::new("default", "Default", "sh"),
            TerminalProfile::new("zsh", "zsh", "zsh").with_args(["-l"]),
        ],
        Some(TerminalProfileId::new("default")),
    );
    assert_eq!(
        resolve_profile(&profiles, None)
            .unwrap()
            .map(|profile| profile.id.as_str()),
        Some("default")
    );
    assert_eq!(
        resolve_profile(&profiles, Some(&TerminalProfileId::new("zsh")))
            .unwrap()
            .unwrap()
            .args,
        vec!["-l"]
    );
    assert!(
        resolve_profile(&profiles, Some(&TerminalProfileId::new("missing"))).is_err(),
        "unknown profile IDs must be rejected"
    );
}

#[test]
fn profiles_without_a_published_default_resolve_to_none() {
    let profiles = TerminalProfiles::new(
        vec![TerminalProfile::new("bash", "bash", "bash")],
        Some(TerminalProfileId::new("missing")),
    );
    assert!(resolve_profile(&profiles, None).unwrap().is_none());
}

struct FakeHost(Rc<RefCell<Vec<String>>>);
impl TerminalHost for FakeHost {
    fn information(&self) -> Result<process_info::Information, String> {
        Ok(process_info::Information {
            pty: process_info::PtyKind::Conpty,
            default_shell: process_info::Command {
                program: "shell".into(),
                arguments: vec![],
            },
        })
    }
    fn spawn(&self, command: &sessions::SpawnRequest) -> Result<String, String> {
        assert_eq!(command.working_directory, ".");
        self.0.borrow_mut().push("spawn".into());
        Ok("pty-1".into())
    }
    fn attach(&self, _: &str) -> Result<(), String> {
        self.0.borrow_mut().push("attach".into());
        Ok(())
    }
    fn detach(&self, _: &str) -> Result<(), String> {
        self.0.borrow_mut().push("detach".into());
        Ok(())
    }
    fn write(&self, _: &str, bytes: &[u8]) -> Result<(), String> {
        assert_eq!(bytes, b"hello");
        self.0.borrow_mut().push("write".into());
        Ok(())
    }
    fn resize(&self, _: &str, _: sessions::Size) -> Result<(), String> {
        Ok(())
    }
    fn read(&self, _: &str, _: u64, _: u32, _: u32) -> Result<sessions::Output, String> {
        Ok(sessions::Output {
            bytes: b"ok".to_vec(),
            next: 2,
            lost_before: None,
            exit: None,
            read_error: None,
            write_error: None,
        })
    }
    fn kill(&self, _: &str) -> Result<(), String> {
        self.0.borrow_mut().push("kill".into());
        Ok(())
    }
    fn forget(&self, _: &str) -> Result<(), String> {
        self.0.borrow_mut().push("forget".into());
        Ok(())
    }
}

#[test]
fn sessions_use_only_the_supplied_host_and_respect_workspace_context() {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut logic = TerminalLogic::new(Box::new(FakeHost(calls.clone())));
    let start = r#"{"profile":null,"working_directory":".","columns":80,"rows":24}"#;
    let result: v1::StartResponse = serde_json::from_str(
        &logic
            .dispatch(v1::START_PROFILE, start, "client-a", "workspace-a")
            .unwrap(),
    )
    .unwrap();
    let request = serde_json::json!({"id": result.id, "bytes": [104,101,108,108,111]}).to_string();
    assert!(
        logic
            .dispatch(v1::WRITE, &request, "client-a", "workspace-b")
            .is_err()
    );
    logic
        .dispatch(v1::WRITE, &request, "client-a", "workspace-a")
        .unwrap();
    let read = serde_json::json!({"id": result.id, "offset": 0, "max_bytes": 8, "timeout_ms": 0})
        .to_string();
    let output: v1::ReadResponse = serde_json::from_str(
        &logic
            .dispatch(v1::READ, &read, "client-a", "workspace-a")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(output.bytes, b"ok");
    logic.deactivate();
    assert_eq!(
        &*calls.borrow(),
        &["spawn", "attach", "write", "kill", "detach"]
    );
}

#[test]
fn instances_on_the_same_thread_do_not_share_sessions_or_hosts() {
    let first_calls = Rc::new(RefCell::new(Vec::new()));
    let second_calls = Rc::new(RefCell::new(Vec::new()));
    let mut first = TerminalLogic::new(Box::new(FakeHost(first_calls.clone())));
    let mut second = TerminalLogic::new(Box::new(FakeHost(second_calls.clone())));
    let start = r#"{"profile":null,"working_directory":".","columns":80,"rows":24}"#;
    let started: v1::StartResponse = serde_json::from_str(
        &first
            .dispatch(v1::START_PROFILE, start, "client", "workspace")
            .unwrap(),
    )
    .unwrap();
    let request = serde_json::json!({"id": started.id, "bytes": [104,101,108,108,111]}).to_string();
    assert!(
        second
            .dispatch(v1::WRITE, &request, "client", "workspace")
            .is_err()
    );
    second
        .dispatch(v1::START_PROFILE, start, "client", "workspace")
        .unwrap();
    first.deactivate();
    second
        .dispatch(v1::WRITE, &request, "client", "workspace")
        .unwrap();
    assert_eq!(
        &*first_calls.borrow(),
        &["spawn", "attach", "kill", "detach"]
    );
    assert_eq!(&*second_calls.borrow(), &["spawn", "attach", "write"]);
    second.deactivate();
}
