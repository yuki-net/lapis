use host_app::BackendClient;
use std::{ffi::OsString, path::PathBuf};
type Error = Box<dyn std::error::Error + Send + Sync>;

pub(super) fn open_picker(directory: PathBuf) -> Result<(), String> {
    let mut command =
        std::process::Command::new(std::env::current_exe().map_err(|error| error.to_string())?);
    command
        .arg("--connect-host")
        .arg("--state-directory")
        .arg(directory);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command.spawn().map_err(|error| error.to_string())?;
    Ok(())
}

pub(super) struct Startup {
    pub backend: BackendClient,
    pub root: Option<PathBuf>,
    pub directory: PathBuf,
    pub connector_directory: PathBuf,
    /// Remote Host の表示情報。Local Host は接続後に解決する。
    pub connection: Option<host_app::HostProfileInfo>,
}
impl Startup {
    pub fn open(arguments: &[OsString]) -> Result<Option<Self>, Error> {
        let directory = option(arguments, "--state-directory")?
            .map(PathBuf::from)
            .map(Ok)
            .unwrap_or_else(default_state_directory)?;
        let directory = if directory.is_absolute() {
            directory
        } else {
            std::env::current_dir()?.join(directory)
        };
        // 接続先は CLI、環境変数の順に解決する。どちらも無ければローカルHostを起動する。
        let host_file = option(arguments, "--host")?.map(PathBuf::from).or_else(|| {
            std::env::var_os("SNOWFAIRY_HOST_FILE")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        });
        let host_file = if arguments.iter().any(|value| value == "--connect-host") {
            let chosen = rfd::FileDialog::new()
                .set_title("Hostの招待または接続profileを開く")
                .set_directory(directory.join("hosts"))
                .add_filter("Host", &["json", "host"])
                .pick_file();
            let Some(chosen) = chosen else {
                return Ok(None);
            };
            Some(chosen)
        } else {
            host_file
        };
        if let Some(path) = host_file {
            let (backend, root, profile) =
                host_app::open_host_file(&path, &directory.join("hosts"))?;
            eprintln!("Host接続profile: {}", profile.display());
            let connection = host_app::host_profile_info(&profile)?;
            let connector_directory = directory.clone();
            let directory = directory
                .join("views")
                .join(profile.file_stem().ok_or("Host profile名が不正です")?);
            Ok(Some(Self {
                backend,
                root: Some(root),
                directory,
                connector_directory,
                connection: Some(connection),
            }))
        } else {
            let hosts_directory = local_hosts_directory(arguments, &directory)?;
            let backend = match local_host_executable(arguments)? {
                Some(executable) => BackendClient::local(executable, hosts_directory),
                None => BackendClient::local_in(hosts_directory)?,
            };
            Ok(Some(Self {
                backend,
                root: None,
                connector_directory: directory.clone(),
                directory,
                connection: None,
            }))
        }
    }
}
fn option<'a>(arguments: &'a [OsString], name: &str) -> Result<Option<&'a OsString>, Error> {
    match arguments.iter().rposition(|value| value == name) {
        Some(index) => Ok(Some(
            arguments
                .get(index + 1)
                .filter(|value| !value.to_string_lossy().starts_with("--"))
                .ok_or("optionに値がありません")?,
        )),
        None => Ok(None),
    }
}

mod hosts;
mod state;

use hosts::{local_host_executable, local_hosts_directory};
use state::default_state_directory;

#[cfg(test)]
mod tests;
