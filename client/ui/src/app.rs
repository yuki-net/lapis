use client_state::{
    ConversationSession, EditorSession, ProcessSession, SettingsSession, WorkspaceSearchSession,
};
use client_terminal_state::TerminalSession;
use gpui::{App, AppContext, Application};

use crate::root::DesktopRoot;

/// Workspace の view state 共有のハンドル。Desktop は購読 session、Web は watch。
pub use client_runtime::session_view::SessionViewHandle;

pub(crate) use client_shell::actions::*;
pub(crate) use client_shell::commands::InvokeCommand;
pub use client_shell::{ConnectionIdentity, WorkspaceOption};
pub(crate) fn shortcut_label(
    cx: &gpui::App,
    command: &protocol_types::extension_ui::CommandId,
) -> String {
    cx.try_global::<crate::keymap::KeymapRegistry>()
        .map(|registry| registry.shortcut_label(command))
        .unwrap_or_default()
}

pub type WebAccessSource =
    std::sync::Arc<dyn Fn() -> Option<client_state::WebAccess> + Send + Sync>;

#[cfg(not(target_family = "wasm"))]
pub type ExtensionManager = std::sync::Arc<
    dyn Fn(protocol_types::editor_core::WorkspaceId, String, bool) -> Result<(), String>
        + Send
        + Sync,
>;

#[cfg(not(target_family = "wasm"))]
pub type ExtensionCapabilityManager = std::sync::Arc<
    dyn Fn(
            protocol_types::editor_core::WorkspaceId,
            String,
            Option<client_state::HostExtensionSetCapabilityRequest>,
        ) -> Result<client_state::HostExtensionCapabilitiesResponse, String>
        + Send
        + Sync,
>;

/// 外部拡張の Client 実装を作る。Window ごとに 1 度だけ呼ぶ。
pub type ExtensionsFactory =
    std::sync::Arc<dyn Fn() -> Vec<Box<dyn crate::composition::ClientExtension>> + Send + Sync>;

pub struct DesktopServices {
    pub(crate) connect_host: Option<std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
    pub(crate) connection: Option<ConnectionIdentity>,
    /// 外部拡張の Client 実装。Window ごとに個体を作り直す。
    pub(crate) extensions: ExtensionsFactory,
    pub(crate) terminal: TerminalSession,
    pub(crate) extension_terminal: bool,
    pub(crate) search: WorkspaceSearchSession,
    pub(crate) conversation: ConversationSession,
    pub(crate) settings: SettingsSession,
    pub(crate) process: ProcessSession,
    /// ローカル Web の接続情報を集める経路。Web を使わない構成では `None`。
    pub(crate) web_access: Option<WebAccessSource>,
    /// Desktop からの Web 招待発行と端末管理。リモート接続では `None`。
    pub(crate) web_access_control: Option<std::sync::Arc<dyn client_state::WebAccessControl>>,
    pub(crate) workbench_watch: Option<client_state::WorkbenchWatch>,
    /// アプリ側の更新処理。install layout を検出できない実行では持たない。
    pub(crate) updater: Option<UpdaterHandle>,
    /// Workspace の view state 共有。Web は接続側の watch をそのまま渡す。
    pub(crate) session_view: Option<SessionViewHandle>,
    /// 直近の公開宣言とウィンドウ配置。保存先を持たない実行では `None`。
    pub(crate) declaration_cache: Option<client_state::DeclarationCache>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) extension_loader: Option<crate::extension_loading::Loader>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) extension_manager: Option<ExtensionManager>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) extension_capability_manager: Option<ExtensionCapabilityManager>,
}

/// 更新処理の共有 handle。UI は Controller だけを呼び、状態は Watch を購読する。
#[derive(Clone)]
pub struct UpdaterHandle {
    pub(crate) controller: std::sync::Arc<dyn client_state::UpdateController>,
    pub(crate) watch: client_state::UpdateWatch,
    pub(crate) interval: std::time::Duration,
    /// 設定変更の通知。方針が変わったときだけ再確認する。
    pub(crate) settings_changed: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
}

impl UpdaterHandle {
    pub fn new(
        controller: std::sync::Arc<dyn client_state::UpdateController>,
        watch: client_state::UpdateWatch,
        interval: std::time::Duration,
    ) -> Self {
        Self {
            controller,
            watch,
            interval,
            settings_changed: None,
        }
    }

    pub fn with_settings_changed(mut self, changed: impl Fn() + Send + Sync + 'static) -> Self {
        self.settings_changed = Some(std::sync::Arc::new(changed));
        self
    }

    pub fn notify_settings_changed(&self) {
        if let Some(changed) = &self.settings_changed {
            changed();
        }
    }
}

impl DesktopServices {
    pub fn new(
        terminal: TerminalSession,
        search: WorkspaceSearchSession,
        conversation: ConversationSession,
        settings: SettingsSession,
    ) -> Self {
        Self {
            connect_host: None,
            connection: None,
            extensions: std::sync::Arc::new(Vec::new),
            terminal,
            extension_terminal: false,
            search,
            conversation,
            settings,
            process: ProcessSession::unavailable(),
            web_access: None,
            web_access_control: None,
            workbench_watch: None,
            updater: None,
            session_view: None,
            declaration_cache: None,
            #[cfg(not(target_family = "wasm"))]
            extension_loader: None,
            #[cfg(not(target_family = "wasm"))]
            extension_manager: None,
            #[cfg(not(target_family = "wasm"))]
            extension_capability_manager: None,
        }
    }
    pub fn with_web_access_control(
        mut self,
        web: std::sync::Arc<dyn client_state::WebAccessControl>,
    ) -> Self {
        self.web_access_control = Some(web);
        self
    }
    /// 宣言とウィンドウ配置のローカルキャッシュを有効にする。
    pub fn with_declaration_cache(mut self, cache: client_state::DeclarationCache) -> Self {
        self.declaration_cache = Some(cache);
        self
    }
    /// Composition Root が組み立てる外部拡張の Client 実装を設定する。
    pub fn with_extensions(
        mut self,
        build: impl Fn() -> Vec<Box<dyn crate::composition::ClientExtension>> + Send + Sync + 'static,
    ) -> Self {
        self.extensions = std::sync::Arc::new(build);
        self
    }
    /// 拡張版 Terminal を使用する構成では Host の宣言で利用可否を決める。
    pub fn with_extension_terminal(mut self, enabled: bool) -> Self {
        self.extension_terminal = enabled;
        self
    }
    pub fn with_connection_identity(mut self, connection: ConnectionIdentity) -> Self {
        self.connection = Some(connection);
        self
    }
    /// ローカル Web の接続情報を、表示のたびに集め直す供給元を設定する。
    /// 起動構成によっては表示できないため、供給元自体が `None` を返してよい。
    pub fn with_web_access(
        mut self,
        access: impl Fn() -> Option<client_state::WebAccess> + Send + Sync + 'static,
    ) -> Self {
        self.web_access = Some(std::sync::Arc::new(access));
        self
    }
    pub fn with_host_connector(
        mut self,
        connector: impl Fn() -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.connect_host = Some(std::sync::Arc::new(connector));
        self
    }
    pub fn with_workbench_watch(mut self, watch: client_state::WorkbenchWatch) -> Self {
        self.workbench_watch = Some(watch);
        self
    }
    /// Workspace の view state 共有を有効にする。
    pub fn with_session_view(mut self, sync: SessionViewHandle) -> Self {
        self.session_view = Some(sync);
        self
    }
    /// 拡張宣言の非同期取得を接続ごとに開始する。
    #[cfg(not(target_family = "wasm"))]
    pub fn with_extension_loader(
        mut self,
        loader: impl Fn(
            protocol_types::editor_core::WorkspaceId,
            u64,
            client_state::ExtensionContributionSession,
            std::sync::mpsc::Receiver<()>,
        ) + Send
        + Sync
        + 'static,
    ) -> Self {
        self.extension_loader = Some(std::sync::Arc::new(loader));
        self
    }
    #[cfg(not(target_family = "wasm"))]
    pub fn with_extension_manager(
        mut self,
        manager: impl Fn(protocol_types::editor_core::WorkspaceId, String, bool) -> Result<(), String>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.extension_manager = Some(std::sync::Arc::new(manager));
        self
    }
    #[cfg(not(target_family = "wasm"))]
    pub fn with_extension_capability_manager(
        mut self,
        manager: impl Fn(
            protocol_types::editor_core::WorkspaceId,
            String,
            Option<client_state::HostExtensionSetCapabilityRequest>,
        ) -> Result<client_state::HostExtensionCapabilitiesResponse, String>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.extension_capability_manager = Some(std::sync::Arc::new(manager));
        self
    }
    pub fn session_view(&self) -> Option<&SessionViewHandle> {
        self.session_view.as_ref()
    }
    pub fn with_process_session(mut self, process: ProcessSession) -> Self {
        self.process = process;
        self
    }
    /// アプリ側の更新処理を有効にする。install layout を検出できたときだけ呼ぶ。
    pub fn with_updater(mut self, updater: UpdaterHandle) -> Self {
        self.updater = Some(updater);
        self
    }
    pub fn workbench_watch(&self) -> Option<&client_state::WorkbenchWatch> {
        self.workbench_watch.as_ref()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InitialView {
    pub empty_window: bool,
    #[doc(hidden)]
    pub native_window_smoke: bool,
    pub show_terminal: bool,
}

/// ネイティブ Desktop のイベントループを開始するための Application を作る。
#[cfg(not(target_family = "wasm"))]
pub fn desktop_application() -> Application {
    Application::new().with_assets(crate::components::IconAssets)
}

/// 診断ログの tracing subscriber を初期化する（Debug は Console 用 store も含む）。
#[cfg(not(target_family = "wasm"))]
pub fn init_tracing() {
    #[cfg(debug_assertions)]
    let _ = crate::devtools::console::init_subscriber();
    // Release でも保存失敗などのエラーを stderr に残す
    #[cfg(not(debug_assertions))]
    init_release_tracing();
}

/// Desktop UI がイベントループ開始時に必要とする App Global と Keymap を初期化する。
#[cfg(not(target_family = "wasm"))]
pub fn initialize(cx: &mut App, services: &DesktopServices) {
    let settings = services.settings.settings();
    client_ui_kit::theme::init(
        &protocol_types::extension_ui::ThemeId::new(settings.theme().to_owned()),
        settings.syntax_theme(),
        cx,
    );
    crate::features::settings_coordinator::SettingsCoordinator::init(services.settings.clone(), cx);
    #[cfg(all(feature = "hot-reload", debug_assertions))]
    crate::hot_reload::init(cx);
    crate::keymap::gpui::bind_keys(cx);
    cx.set_global(client_shell::ShortcutLabels(Some(shortcut_label)));
    #[cfg(debug_assertions)]
    crate::devtools::init(cx);
    #[cfg(all(debug_assertions, not(target_family = "wasm")))]
    cx.set_global(client_shell::DevtoolsToggle(Some(
        crate::devtools::toggle_devtool,
    )));
}

/// 最後の Window が閉じたときに、保留中の保存完了後にアプリを終了する。
#[cfg(not(target_family = "wasm"))]
pub fn on_last_window_closed(cx: &mut App) {
    cx.on_window_closed(|cx| {
        if cx.windows().is_empty() {
            let coordinator =
                crate::features::settings_coordinator::SettingsCoordinator::shared(cx);
            coordinator.update(cx, |coordinator, cx| coordinator.quit_after_pending(cx));
        }
    })
    .detach();
}

/// Release ビルドでも tracing のエラーを stderr に出力する。
#[cfg(all(not(debug_assertions), not(target_family = "wasm")))]
pub(crate) fn init_release_tracing() {
    use tracing_subscriber::Layer;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let stderr_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_filter(tracing_subscriber::filter::LevelFilter::INFO);
    let _ = tracing_subscriber::registry().with(stderr_layer).try_init();
}

#[derive(Clone)]
pub(crate) struct WindowFactory {
    connect_host: Option<std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>>,
    connection: Option<ConnectionIdentity>,
    repository: std::sync::Arc<dyn protocol_types::workspace::WorkspaceRepository>,
    dialog: std::sync::Arc<dyn client_state::WorkspaceDialog>,
    state: std::sync::Arc<dyn client_state::WorkspaceStateRepository>,
    documents: std::sync::Arc<dyn protocol_types::document::DocumentConnection>,
    extensions: ExtensionsFactory,
    terminal: std::sync::Arc<dyn protocol_types::terminal::TerminalBackend>,
    extension_terminal: bool,
    search: std::sync::Arc<dyn protocol_types::workspace::WorkspaceSearchBackend>,
    conversation: std::sync::Arc<dyn client_state::ConversationRepository>,
    settings: SettingsSession,
    process: ProcessSession,
    updater: Option<UpdaterHandle>,
    web_access: Option<WebAccessSource>,
    web_access_control: Option<std::sync::Arc<dyn client_state::WebAccessControl>>,
    session_view: Option<SessionViewHandle>,
    #[cfg(not(target_family = "wasm"))]
    extension_loader: Option<crate::extension_loading::Loader>,
    #[cfg(not(target_family = "wasm"))]
    extension_manager: Option<ExtensionManager>,
    #[cfg(not(target_family = "wasm"))]
    extension_capability_manager: Option<ExtensionCapabilityManager>,
}
impl WindowFactory {
    pub(crate) fn path_scope(&self) -> Option<std::path::PathBuf> {
        self.dialog.path_scope()
    }
    pub(crate) fn new(editor: &EditorSession, services: &DesktopServices) -> Self {
        Self {
            connect_host: services.connect_host.clone(),
            connection: services.connection.clone(),
            repository: editor.repository(),
            dialog: editor.file_dialog(),
            state: editor.state_repository(),
            documents: editor.document_connection(),
            extensions: services.extensions.clone(),
            terminal: services.terminal.backend(),
            extension_terminal: services.extension_terminal,
            search: services.search.backend(),
            conversation: services.conversation.repository(),
            settings: services.settings.clone(),
            process: services.process.clone(),
            updater: services.updater.clone(),
            web_access: services.web_access.clone(),
            web_access_control: services.web_access_control.clone(),
            session_view: services.session_view.clone(),
            #[cfg(not(target_family = "wasm"))]
            extension_loader: services.extension_loader.clone(),
            #[cfg(not(target_family = "wasm"))]
            extension_manager: services.extension_manager.clone(),
            #[cfg(not(target_family = "wasm"))]
            extension_capability_manager: services.extension_capability_manager.clone(),
        }
    }
    pub(crate) fn build(self) -> (EditorSession, DesktopServices) {
        let editor =
            EditorSession::new_empty(self.repository, self.dialog, self.state, self.documents);
        let conversation = ConversationSession::new(self.conversation, editor.snapshot());
        let mut services = DesktopServices::new(
            TerminalSession::new(self.terminal),
            WorkspaceSearchSession::new(self.search),
            conversation,
            self.settings,
        );
        services.extensions = self.extensions;
        services.connect_host = self.connect_host;
        services.extension_terminal = self.extension_terminal;
        services.connection = self.connection;
        services.process = self.process;
        services.updater = self.updater;
        services.web_access = self.web_access;
        services.web_access_control = self.web_access_control;
        services.session_view = self.session_view;
        #[cfg(not(target_family = "wasm"))]
        {
            services.extension_loader = self.extension_loader;
            services.extension_manager = self.extension_manager;
            services.extension_capability_manager = self.extension_capability_manager;
        }
        (editor, services)
    }
    pub(crate) fn open_host(self) -> Result<(), String> {
        self.connect_host
            .ok_or_else(|| "この起動構成ではHost接続を開けません".to_owned())?()
    }
}
/// Opens an independent root window; an opening failure leaves no new window and is not returned.
pub fn open_desktop_window(
    editor: EditorSession,
    services: DesktopServices,
    initial: InitialView,
    cx: &mut App,
) {
    let locale_id = services.settings.settings().locale();
    let workspace_name = services
        .connection
        .as_ref()
        .and_then(|connection| connection.workspace_name.clone())
        .unwrap_or_else(|| editor.workspace_name().to_owned());
    let workspace_id = services
        .connection
        .as_ref()
        .and_then(|connection| connection.workspace_id.clone())
        .or_else(|| editor.workspace_id().map(|id| id.as_str().to_owned()));
    let title = client_state::window_title(Some(&workspace_name), workspace_id.as_deref());
    let result = cx.open_window(
        crate::desktop::window_options_with_title(cx, title),
        move |window, cx| cx.new(|cx| DesktopRoot::new(editor, services, initial, window, cx)),
    );
    if let Err(error) = result {
        tracing::error!(target: "snowfairy::app", "Windowを開けませんでした: {error}");
        let mut locale = client_ui_kit::localization::Localizer::bundled();
        locale.set_active(&locale_id);
        let title = locale.resolve(&protocol_types::localization::MessageId::new(
            "notification.error.window",
        ));
        client_ui_kit::notification::publish_error(
            cx,
            "window.creation_failed",
            &title,
            error.to_string(),
        );
    }
}
