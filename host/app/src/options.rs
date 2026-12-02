use std::path::PathBuf;

use crate::Error;

pub(super) struct Options {
    pub(super) workspace: PathBuf,
    pub(super) certificate: PathBuf,
    pub(super) listen: std::net::SocketAddr,
    /// 外部へ案内する接続先。未指定なら待受アドレス、wildcard 待受なら NIC から選ぶ。
    pub(super) advertise: Option<std::net::SocketAddr>,
    pub(super) state_directory: Option<PathBuf>,
    pub(super) invitation: Option<PathBuf>,
    pub(super) replace_certificate: bool,
    pub(super) development_extensions: bool,
}

impl Options {
    pub(super) fn parse(
        arguments: impl Iterator<Item = std::ffi::OsString>,
    ) -> Result<Self, Error> {
        let mut arguments = arguments;
        let mut workspace = None;
        let mut certificate = None;
        let mut listen = "127.0.0.1:4787".parse()?;
        let mut advertise = None;
        let mut state_directory = None;
        let mut invitation = None;
        let mut replace_certificate = false;
        let mut development_extensions = false;
        while let Some(argument) = arguments.next() {
            if argument == "--replace-certificate" {
                replace_certificate = true;
                continue;
            }
            if argument == "--development-extensions" {
                development_extensions = true;
                continue;
            }
            let value = arguments.next().ok_or("option requires a value")?;
            match argument.to_str() {
                Some("--workspace") => workspace = Some(PathBuf::from(value)),
                Some("--certificate") => certificate = Some(PathBuf::from(value)),
                Some("--listen") => listen = value.to_str().ok_or("invalid address")?.parse()?,
                Some("--advertise") => {
                    advertise = Some(value.to_str().ok_or("invalid address")?.parse()?)
                }
                Some("--state-directory") => state_directory = Some(PathBuf::from(value)),
                Some("--invitation") => invitation = Some(PathBuf::from(value)),
                _ => return Err("unknown option".into()),
            }
        }
        let options = Self {
            workspace: workspace.ok_or("--workspace is required")?,
            certificate: certificate.ok_or("--certificate is required")?,
            listen,
            advertise,
            state_directory,
            invitation,
            replace_certificate,
            development_extensions,
        };
        if let Some(advertise) = options.advertise
            && (advertise.ip().is_unspecified() || advertise.port() == 0)
        {
            return Err("--advertise must be a concrete host:port".into());
        }
        if options.development_extensions && !options.listen.ip().is_loopback() {
            return Err("development extensions require a loopback listen address".into());
        }
        if options.development_extensions && options.state_directory.is_none() {
            return Err("development extensions require a state directory".into());
        }
        Ok(options)
    }
}
