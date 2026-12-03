use super::*;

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
