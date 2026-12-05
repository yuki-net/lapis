mod connection;
mod desktop;
mod extension_dispatch;
mod extension_poll;
mod install;
mod update_fetch;
mod updater;
mod web_access;
#[cfg(target_os = "windows")]
mod window_platform;
mod workspace_dialog;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app_persistence::{
    HostConversationRepository, LocalConversationRepository, LocalUserSettingsRepository,
    LocalWorkspaceStateRepository,
};
use client_state::{
    ConversationRepository, ConversationSession, EditorSession, ProcessSession, SettingsSession,
    WorkspaceSearchSession,
};
use client_terminal_state::TerminalSession;
use host_platform::{ConnectionGate, LocalWorkspaceSearchBackend, LoopbackBackend};

/// Starts the Desktop Client. Host関連のモード (--managed-host / --task-worker) は
/// `snowfairy-host.exe` が担当するため、このbinaryでは処理しない。
fn main() {
    let arguments = std::env::args_os().collect::<Vec<_>>();
    let Some(startup) = connection::Startup::open(&arguments).unwrap_or_else(|error| {
        let error = connection_hint(&error);
        if arguments
            .iter()
            .any(|argument| argument == "--connect-host")
        {
            rfd::MessageDialog::new()
                .set_title("Hostに接続できません")
                .set_description(&error)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        eprintln!("Host接続に失敗しました: {error}");
        std::process::exit(1);
    }) else {
        return;
    };
    let mut host_profile = startup.connection.clone();
    let is_remote = startup.root.is_some();
    let use_loopback = is_remote || arguments.iter().any(|value| value == "--loopback");
    let connection = if is_remote {
        ConnectionGate::default()
    } else {
        ConnectionGate::connected()
    };
    let host = startup.backend;
    let state = Arc::new(LocalWorkspaceStateRepository::new(
        startup.directory.join("session-v1.txt"),
    ));
    let mut session = if let Some(root) = startup.root.as_ref() {
        use client_state::WorkspaceStateRepository;
        let mut session = EditorSession::new_empty(
            host.workspaces(),
            Arc::new(workspace_dialog::RemoteWorkspaceDialog(root.clone())),
            state.clone(),
            host.documents(),
        );
        let restored = state.load().unwrap_or_else(|error| {
            eprintln!("復元状態を読み込めません: {error}");
            std::process::exit(1);
        });
        if let Some(snapshot) = restored {
            session.restore_snapshot(snapshot).unwrap_or_else(|error| {
                eprintln!("Remoteの復元に失敗しました: {error}");
                std::process::exit(1);
            });
        } else {
            session
                .open_workspace(root.clone())
                .unwrap_or_else(|error| {
                    eprintln!("Remoteを開けません: {error}");
                    std::process::exit(1);
                });
        }
        session
    } else {
        EditorSession::new(
            host.workspaces(),
            Arc::new(workspace_dialog::NativeWorkspaceDialog),
            state,
            host.documents(),
        )
    };
    if let Some(index) = option_index(&arguments, "--workspace") {
        let Some(root) = arguments.get(index + 1).map(std::path::PathBuf::from) else {
            eprintln!(
                "Usage: {} --workspace <directory>",
                protocol_types::app_identity::DESKTOP.binary_name
            );
            std::process::exit(2);
        };
        let should_open = session
            .workspace_root()
            .map(|current| !same_workspace(current, &root))
            .unwrap_or(true);
        if should_open && let Err(error) = session.open_workspace(root) {
            eprintln!("Workspace open failed: {error}");
            std::process::exit(1);
        }
    }
    let local_conversations = Arc::new(LocalConversationRepository::new(
        startup.directory.join("conversations-v1.json"),
    ));
    let workbench_watch = client_state::WorkbenchWatch::new();
    // Workspace view の共有は接続時に遅延して購読する。Workspace を持たない Window でも
    // 後から Workspace を開いたときに同じ SessionViewSync を使えるよう常に作る。
    let session_view = client_state::SessionViewHandle::new(std::sync::Arc::new(
        client_state::SessionViewSync::new(
            host.session_view(),
            client_state::SessionViewWatch::new(),
        ),
    ));
    // Workbench 共有は起動時の Workspace に依存させない。Workspace を持たない Window でも
    // 後から開いた Workspace で最初の snapshot が set_workspace を呼び、同期を開始する。
    let conversation_repository: Arc<dyn ConversationRepository> =
        Arc::new(HostConversationRepository::new(
            local_conversations,
            host.workbench(),
            workbench_watch.clone(),
        ));
    let mut conversation_session =
        ConversationSession::new(conversation_repository, session.snapshot());
    if let Some(root) = session.workspace_root().map(ToOwned::to_owned)
        && conversation_session.load_error().is_none()
        && conversation_session
            .active_record()
            .is_some_and(|record| record.workspace.root.as_ref() != Some(&root))
        && let Err(error) = conversation_session.open_project(&mut session, root)
    {
        eprintln!("Project/Conversationの復元に失敗しました: {error}");
    }
    let settings_session = SettingsSession::load(Arc::new(
        LocalUserSettingsRepository::in_directory(&startup.directory),
    ))
    .unwrap_or_else(|error| {
        eprintln!("Global settings load failed: {error}");
        SettingsSession::load(Arc::new(LocalUserSettingsRepository::new(
            std::env::temp_dir().join("snowfairy-settings-fallback.json"),
        )))
        .expect("temporary global settings must be available")
    });
    if let Err(error) = conversation_session.restore_matching_workspace(&mut session) {
        eprintln!("Conversation restore failed: {error}");
    }
    if let Some(index) = option_index(&arguments, "--open-file") {
        let Some(path) = arguments.get(index + 1).map(std::path::PathBuf::from) else {
            eprintln!(
                "Usage: {} --open-file <path>",
                protocol_types::app_identity::DESKTOP.binary_name
            );
            std::process::exit(2);
        };
        let path = if path.is_absolute() {
            path
        } else {
            session
                .workspace_root()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join(path)
        };
        if let Err(error) = session.open_path(path) {
            eprintln!("File open failed: {error}");
            std::process::exit(1);
        }
    }
    if let Some(warning) = session.restore_warning() {
        eprintln!("{warning}");
    }
    if let Some(root) = session.workspace_root() {
        host.register_workspace(root)
            .expect("Workspace registration must succeed");
    }
    if host_profile.is_none() {
        host_profile = host.host_info();
    }
    // Host の識別情報が無い remote でも、接続ごとの views ディレクトリを
    // scope にして別 Host の宣言を混ぜない。
    let cache_scope = Some(
        host_profile
            .as_ref()
            .map(|info| info.host_id.clone().unwrap_or_else(|| info.name.clone()))
            .unwrap_or_else(|| {
                if is_remote {
                    format!("state:{}", startup.directory.display())
                } else {
                    "local".to_owned()
                }
            }),
    );
    let declaration_cache = client_state::DeclarationCache::scoped(
        std::sync::Arc::new(app_persistence::LocalDeclarationCacheRepository::user_default()),
        cache_scope,
    );
    let extension_dispatch: std::sync::Arc<dyn client_state::ExtensionDispatch> =
        std::sync::Arc::new(extension_dispatch::DesktopExtensionDispatch::new(
            host.clone().into(),
            !is_remote,
        ));
    let local_processes = host_local_process::LocalProcessRegistry::new(
        protocol_types::process::ProcessOrigin::Desktop,
    );
    let terminal_backend: Arc<dyn protocol_types::terminal::TerminalBackend> = host.terminals();
    let terminal_session = TerminalSession::new(terminal_backend);
    let search_session = if use_loopback {
        WorkspaceSearchSession::new(Arc::new(LoopbackBackend::new(
            Arc::new(LocalWorkspaceSearchBackend),
            connection,
        )))
    } else {
        WorkspaceSearchSession::new(Arc::new(LocalWorkspaceSearchBackend))
    };

    let show_terminal = arguments.iter().any(|value| value == "--show-terminal");
    let initial_view = client_ui::InitialView {
        empty_window: false,
        native_window_smoke: arguments.iter().any(|value| value == "--window-host-smoke"),
        show_terminal,
    };
    let connection_identity = host_profile
        .map(|info| client_ui::ConnectionIdentity {
            host_name: Some(info.name),
            host_id: info.host_id,
            ..Default::default()
        })
        .or_else(|| {
            (!is_remote).then(|| client_ui::ConnectionIdentity {
                host_name: Some("Local Host".to_owned()),
                ..Default::default()
            })
        });
    let poll_cache = declaration_cache.clone();
    let mut desktop_services = client_ui::DesktopServices::new(
        terminal_session,
        search_session,
        conversation_session,
        settings_session.clone(),
    )
    .with_extensions({
        let dispatch = extension_dispatch.clone();
        move || vec![app_extensions::git(dispatch.clone())]
    })
    .with_declaration_cache(declaration_cache)
    .with_extension_terminal(true)
    .with_workbench_watch(workbench_watch)
    .with_session_view(session_view)
    .with_extension_loader({
        let host = host.clone();
        move |workspace, generation, contributions, cancelled| {
            let host = host.clone();
            let declaration_cache = poll_cache.clone();
            let _worker = std::thread::spawn(move || {
                extension_poll::run(
                    contributions,
                    generation,
                    cancelled,
                    Duration::from_secs(2),
                    Some(declaration_cache),
                    || {
                        protocol_wire::WorkspaceId::try_from(&workspace)
                            .map_err(|error| error.to_string())
                            .and_then(|workspace| {
                                host.extensions(workspace)
                                    .map_err(|error| error.to_string())
                            })
                    },
                );
            });
        }
    })
    .with_extension_manager({
        let host = host.clone();
        move |workspace, id, enabled| {
            let workspace = protocol_wire::WorkspaceId::try_from(&workspace)
                .map_err(|error| error.to_string())?;
            host.set_extension_enabled(workspace, id, enabled)
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
    })
    .with_extension_capability_manager({
        let host = host.clone();
        move |workspace, id, action| {
            let workspace = protocol_wire::WorkspaceId::try_from(&workspace)
                .map_err(|error| error.to_string())?;
            if let Some(action) = action {
                host.set_extension_capability(workspace.clone(), action)
                    .map_err(|error| error.to_string())?;
            }
            host.extension_capabilities(workspace, id)
                .map_err(|error| error.to_string())
        }
    })
    .with_process_session(ProcessSession::new(host.processes(), {
        let local: Arc<dyn protocol_types::process::ProcessRegistry> = local_processes;
        Some(local)
    }))
    .with_host_connector(move || connection::open_picker(startup.connector_directory.clone()))
    // 設定の接続ページは Web ページの URL だけを表示する。ページ自体は別プロセスの
    // `snowfairy-web` が配信し、その URL は設定値（未設定なら既定ポートの loopback）を使う。
    .with_web_access(|| Some(web_access::local_web_access()));
    if !is_remote {
        desktop_services = desktop_services
            .with_web_access_control(Arc::new(web_access::LocalWebAccess(host.clone())));
    }
    // 更新は install layout を検出できた実行だけ有効にする。開発用 binary では何もしない。
    if let Some(layout) = install::InstallLayout::detect() {
        layout.record();
        let updater = Arc::new(updater::AppUpdater::new(
            layout.root().to_owned(),
            settings_session,
        ));
        let changed = {
            let updater = updater.clone();
            move || updater.settings_changed()
        };
        desktop_services = desktop_services.with_updater(
            client_ui::UpdaterHandle::new(
                updater.clone(),
                updater.watch(),
                updater::CHECK_INTERVAL,
            )
            .with_settings_changed(changed),
        );
    }
    if let Some(connection) = connection_identity {
        desktop_services = desktop_services.with_connection_identity(connection);
    }
    desktop::run(session, desktop_services, initial_view);
}

fn connection_hint(error: &dyn std::fmt::Display) -> String {
    let error = error.to_string();
    // credential が失効・期限切れの場合は、Owner が発行した招待を開き直して再ペアリングする。
    if error.contains("認証が拒否") || error.contains("UNAUTHORIZED") {
        format!("{error}（Host の招待ファイルを開き直して再ペアリングしてください）")
    } else {
        error
    }
}

fn option_index(arguments: &[std::ffi::OsString], name: &str) -> Option<usize> {
    arguments.iter().rposition(|value| value == name)
}

fn same_workspace(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| -> PathBuf {
        if let Ok(canonical) = std::fs::canonicalize(path) {
            return canonical;
        }
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|directory| directory.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        }
    };
    let left = normalize(left);
    let right = normalize(right);
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

#[cfg(test)]
mod tests {
    use super::{connection_hint, option_index, same_workspace};
    use std::ffi::OsString;
    use std::path::Path;

    #[test]
    fn connection_hint_mentions_repairing_for_auth_rejection() {
        assert!(
            connection_hint(&"Hostの認証が拒否されました")
                .contains("招待ファイルを開き直して再ペアリング")
        );
        assert_eq!(connection_hint(&"別のエラー"), "別のエラー");
    }

    #[test]
    fn repeated_workspace_options_use_the_last_value() {
        let arguments = [
            "snowfairy",
            "--workspace",
            "default-workspace",
            "--workspace",
            "explicit-workspace",
        ]
        .map(OsString::from);
        assert_eq!(option_index(&arguments, "--workspace"), Some(3));
    }

    #[test]
    fn relative_and_absolute_workspace_paths_are_equivalent() {
        let current = std::env::current_dir().expect("current directory");
        assert!(same_workspace(Path::new("."), &current));
    }

    #[test]
    fn different_workspace_paths_are_not_equivalent() {
        let first = tempfile::tempdir().expect("first workspace");
        let second = tempfile::tempdir().expect("second workspace");
        assert!(!same_workspace(first.path(), second.path()));
    }
}
