use std::net::{Ipv4Addr, SocketAddr};

use super::advertise::{resolve_advertise, resolve_advertise_with};
use super::certificate::write_public_certificate;
use super::console::parse_ext_install;
use super::options::Options;

#[test]
fn ext_install_keeps_spaces_in_the_package_path() {
    // 空白を含むパスを分割しない。
    assert_eq!(
        parse_ext_install("/tmp/Snowfairy Packages/a.snowfairy"),
        Some(("/tmp/Snowfairy Packages/a.snowfairy".to_owned(), true))
    );
    assert_eq!(
        parse_ext_install("/tmp/Snowfairy Packages/a.snowfairy --disabled"),
        Some(("/tmp/Snowfairy Packages/a.snowfairy".to_owned(), false))
    );
    // 引用符付きでも同じ。
    assert_eq!(
        parse_ext_install("\"/tmp/Snowfairy Packages/a.snowfairy\""),
        Some(("/tmp/Snowfairy Packages/a.snowfairy".to_owned(), true))
    );
    assert_eq!(
        parse_ext_install("\"/tmp/Snowfairy Packages/a.snowfairy\" --disabled"),
        Some(("/tmp/Snowfairy Packages/a.snowfairy".to_owned(), false))
    );
    // `--disabled` を語の一部に含むパスは option とみなさない。
    assert_eq!(
        parse_ext_install("/tmp/a--disabled.snowfairy"),
        Some(("/tmp/a--disabled.snowfairy".to_owned(), true))
    );
    // Windows のパスもそのまま。
    assert_eq!(
        parse_ext_install(r"C:\Users\me\Snowfairy Ext\a.snowfairy --disabled"),
        Some((r"C:\Users\me\Snowfairy Ext\a.snowfairy".to_owned(), false))
    );
    // パスが無ければ usage。
    assert_eq!(parse_ext_install("   "), None);
    assert_eq!(parse_ext_install("--disabled"), None);
}

#[test]
fn public_certificate_is_replaced_only_when_requested() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("host.der");
    write_public_certificate(&path, b"first", false).unwrap();
    assert!(write_public_certificate(&path, b"second", false).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    write_public_certificate(&path, b"second", true).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"second");
}

#[test]
fn requires_explicit_workspace_and_new_certificate_path() {
    assert!(Options::parse([].into_iter()).is_err());
    assert!(Options::parse(["--workspace", "repo"].map(Into::into).into_iter()).is_err());
    assert!(Options::parse(["--unknown", "value"].map(Into::into).into_iter()).is_err());
    let options = Options::parse(
        ["--workspace", "repo", "--certificate", "host.der"]
            .map(Into::into)
            .into_iter(),
    )
    .unwrap();
    assert!(options.listen.ip().is_loopback());
    assert_eq!(options.workspace, std::path::PathBuf::from("repo"));
    assert!(options.state_directory.is_none());
    assert!(options.advertise.is_none());
    let options = Options::parse(
        [
            "--workspace",
            "repo",
            "--certificate",
            "host.der",
            "--state-directory",
            "state",
            "--advertise",
            "100.64.1.2:4787",
        ]
        .map(Into::into)
        .into_iter(),
    )
    .unwrap();
    assert_eq!(
        options.state_directory,
        Some(std::path::PathBuf::from("state"))
    );
    assert_eq!(options.advertise, Some("100.64.1.2:4787".parse().unwrap()));
    for advertise in ["0.0.0.0:4787", "127.0.0.1:0"] {
        let args = [
            "--workspace",
            "repo",
            "--certificate",
            "host.der",
            "--advertise",
            advertise,
        ];
        assert!(Options::parse(args.map(Into::into).into_iter()).is_err());
    }
    let dev_args = [
        "--workspace",
        "repo",
        "--certificate",
        "host.der",
        "--state-directory",
        "state",
        "--development-extensions",
    ];
    assert!(
        Options::parse(dev_args.map(Into::into).into_iter())
            .unwrap()
            .development_extensions
    );
    let remote_args = [
        "--workspace",
        "repo",
        "--certificate",
        "host.der",
        "--state-directory",
        "state",
        "--listen",
        "0.0.0.0:4787",
        "--development-extensions",
    ];
    assert!(Options::parse(remote_args.map(Into::into).into_iter()).is_err());
    let no_state = [
        "--workspace",
        "repo",
        "--certificate",
        "host.der",
        "--development-extensions",
    ];
    assert!(Options::parse(no_state.map(Into::into).into_iter()).is_err());
}

#[test]
fn advertise_defaults_to_the_concrete_bind_address() {
    let listening: SocketAddr = "127.0.0.1:4787".parse().unwrap();
    assert_eq!(resolve_advertise(listening, None).unwrap(), vec![listening]);
    let advertised: SocketAddr = "100.64.1.2:5000".parse().unwrap();
    assert_eq!(
        resolve_advertise(listening, Some(advertised)).unwrap(),
        vec![advertised]
    );
}

#[test]
fn wildcard_bind_never_advertises_itself() {
    let listening: SocketAddr = "0.0.0.0:4787".parse().unwrap();
    assert!(resolve_advertise_with(listening, None, Vec::new()).is_err());
    let advertised = resolve_advertise_with(
        listening,
        None,
        vec![
            ("en0".to_owned(), Ipv4Addr::new(192, 168, 1, 5)),
            ("tailscale0".to_owned(), Ipv4Addr::new(100, 64, 1, 2)),
            ("en0".to_owned(), Ipv4Addr::new(192, 168, 1, 5)),
        ],
    )
    .unwrap();
    // Tailscale が先頭、重複は畳む。
    assert_eq!(
        advertised,
        vec![
            "100.64.1.2:4787".parse::<SocketAddr>().unwrap(),
            "192.168.1.5:4787".parse().unwrap()
        ]
    );
}
