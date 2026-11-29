//! ブラウザーでDesktop UIを起動する境界。

use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    sync::Arc,
};

use desktop_client::{
    ConversationRepository, ConversationSession, EditorSession, SettingsSession, TaskSession,
    WorkspaceDialog, WorkspaceRepository, WorkspaceSearchSession, WorkspaceStateRepository,
};
use git_state::GitSession;
use terminal_state::TerminalSession;
use document::DocumentConnection;
use git::GitConnection;
use settings::SettingsRepository;
use task::TaskConnection;
use terminal::TerminalBackend;
use wasm_bindgen::prelude::*;
use workspace::WorkspaceSearchBackend;

use desktop_ui::{DesktopServices, InitialView};

thread_local! {
    /// このページが接続した Host URL。設定の接続ページが読み取る。
    static CONNECTED_HOST_URL: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// ブラウザーで開いているページから表示情報を作る。
/// 接続先はページが WebTransport で直接取得するため、Host URL の表示は持たない。
fn web_access() -> Option<desktop_client::WebAccess> {
    let page = web_sys::window()?.location().href().ok();
    let workspace = desktop_client::web_host::connection_info().map(|info| info.workspace_id);
    Some(desktop_client::WebAccess::from_urls(
        page.as_deref(),
        workspace,
    ))
}

thread_local! {
    static APPLICATION: RefCell<Option<gpui_preview::ApplicationHandle>> = const { RefCell::new(None) };
    static READY: Cell<bool> = const { Cell::new(false) };
}

/// Workspace 切替や URL 通知を共通 UI から呼べるようにする。
fn install_bridge() {
    desktop_ui::web_bridge::install(desktop_ui::web_bridge::WebBridge {
        host_sessions,
        task_selected: notify_task_selected,
        workspace_switched: notify_workspace_switched,
    });
}

#[wasm_bindgen::prelude::wasm_bindgen]
pub fn is_ready() -> bool {
    READY.with(Cell::get)
}

/// 接続中の Host/Workspace 識別子と切り替え候補を JSON で返す。
#[wasm_bindgen::prelude::wasm_bindgen(js_name = connectionInfo)]
pub fn connection_info() -> Option<String> {
    desktop_client::web_host::connection_info().and_then(|info| serde_json::to_string(&info).ok())
}

/// Hostの設定が渡された場合はHostへ接続し、無ければメモリー上のWorkspaceで起動する。
/// pairingで新しいcredentialが発行された場合だけ、保存用に返す。
#[wasm_bindgen::prelude::wasm_bindgen]
pub async fn start(
    backend_preference: &str,
    url: Option<String>,
    workspace: Option<String>,
    token: Option<String>,
    credential: Option<String>,
    id_token: Option<String>,
    client_id: String,
    host: Option<String>,
    server_name: Option<String>,
    certificate_sha256: Option<String>,
) -> Result<Option<String>, JsValue> {
    console_error_panic_hook::set_once();
    install_bridge();
    let Some(url) = url else {
        return start_without_host(backend_preference);
    };
    if url.trim().is_empty() {
        return start_without_host(backend_preference);
    }
    CONNECTED_HOST_URL.with(|current| *current.borrow_mut() = Some(url.clone()));
    // 接続先と証明書ハッシュはページの invite fragment から渡される。
    let endpoint = web_transport_endpoint(host, server_name, certificate_sha256)
        .map_err(|error| JsValue::from_str(&error))?;
    let credential = desktop_client::web_host::connect(desktop_client::web_host::HostConfig {
        url,
        endpoint,
        workspace: workspace.unwrap_or_default(),
        client_id,
        token,
        credential,
        id_token,
    })
    .await
    .map_err(|error| JsValue::from_str(&error))?;
    launch_host(backend_preference).map_err(|error| JsValue::from_str(&error))?;
    Ok(credential)
}

fn web_transport_endpoint(
    host: Option<String>,
    server_name: Option<String>,
    certificate_sha256: Option<String>,
) -> Result<desktop_client::web_host::WebTransportEndpoint, String> {
    let host = host
        .filter(|host| !host.trim().is_empty())
        .ok_or("接続先の host:port がありません")?;
    if server_name.is_none_or(|name| name.trim().is_empty()) {
        return Err("接続先の server name がありません".into());
    }
    let certificate_sha256 = certificate_sha256.ok_or("証明書ハッシュがありません")?;
    let certificate_sha256 = decode_hex_32(&certificate_sha256)?;
    desktop_client::web_host::WebTransportEndpoint::from_host(&host, &certificate_sha256)
}

fn decode_hex_32(value: &str) -> Result<[u8; 32], String> {
    let value = value.trim();
    if value.len() != 64 {
        return Err("証明書ハッシュの長さが不正です".into());
    }
    let mut output = [0u8; 32];
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        };
        let high = digit(pair[0]).ok_or("証明書ハッシュが不正です")?;
        let low = digit(pair[1]).ok_or("証明書ハッシュが不正です")?;
        output[index] = (high << 4) | low;
    }
    Ok(output)
}

fn start_without_host(backend_preference: &str) -> Result<Option<String>, JsValue> {
    if !demo_requested() {
        return Err(JsValue::from_str(
            "Host URL を指定してください。Workspace ID を省略した場合は接続時に primary Workspace を取得します。デモは ?demo=1 で起動できます。",
        ));
    }
    start_prototype(backend_preference).map_err(|error| JsValue::from_str(&error))?;
    Ok(None)
}

fn demo_requested() -> bool {
    web_sys::window()
        .and_then(|window| window.location().search().ok())
        .is_some_and(|search| {
            search
                .trim_start_matches('?')
                .split('&')
                .any(|param| param == "demo=1")
        })
}

/// URL の `#/t/<task-id>` で指定された Task。Web の初期選択にだけ使う。
fn requested_task() -> Option<editor_core::ConversationId> {
    let hash = web_sys::window()?.location().hash().ok()?;
    let id = hash.strip_prefix("#/t/")?;
    (!id.is_empty()).then(|| editor_core::ConversationId::new(id))
}

/// 切替後の接続情報をページへ渡し、URL と保存済みの選択を更新させる。
fn notify_workspace_switched() {
    let Some(info) = desktop_client::web_host::connection_info() else {
        return;
    };
    let Some(window) = web_sys::window() else {
        return;
    };
    let Ok(detail) = serde_json::to_string(&info) else {
        return;
    };
    let init = web_sys::CustomEventInit::new();
    init.set_detail(&JsValue::from_str(&detail));
    if let Ok(event) =
        web_sys::CustomEvent::new_with_event_init_dict("lapis:workspace-switched", &init)
    {
        let _ = window.dispatch_event(&event);
    }
}

/// 選択中の Task を URL fragment へ反映するようページへ通知する。
pub(crate) fn notify_task_selected(task: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let init = web_sys::CustomEventInit::new();
    init.set_detail(&JsValue::from_str(task));
    if let Ok(event) = web_sys::CustomEvent::new_with_event_init_dict("lapis:task-selected", &init)
    {
        let _ = window.dispatch_event(&event);
    }
}

fn start_prototype(backend_preference: &str) -> Result<(), String> {
    let backend = Arc::new(crate::prototype::PrototypeBackend::new());
    launch(
        backend,
        crate::prototype::ROOT,
        Some(PathBuf::from(crate::prototype::ROOT).join("README.md")),
        backend_preference,
    )
}

fn launch<T>(
    backend: Arc<T>,
    root: &str,
    initial: Option<PathBuf>,
    backend_preference: &str,
) -> Result<(), String>
where
    T: WorkspaceRepository
        + WorkspaceDialog
        + WorkspaceStateRepository
        + DocumentConnection
        + GitConnection
        + TaskConnection
        + TerminalBackend
        + WorkspaceSearchBackend
        + ConversationRepository
        + SettingsRepository
        + Send
        + Sync
        + 'static,
{
    let mut session = EditorSession::new_empty(
        backend.clone(),
        backend.clone(),
        backend.clone(),
        backend.clone(),
    );
    session
        .open_workspace(PathBuf::from(root))
        .map_err(|error| error.to_string())?;
    let conversation = ConversationSession::new(backend.clone(), session.snapshot());
    if let Some(path) = initial {
        let _ = session.open_path(path);
    }
    let settings = SettingsSession::load(backend.clone()).map_err(|error| error.to_string())?;
    let services = DesktopServices::new(
        TaskSession::new(backend.clone()),
        GitSession::new(backend.clone()),
        TerminalSession::new(backend.clone()),
        WorkspaceSearchSession::new(backend.clone()),
        conversation,
        settings,
    );
    run(session, services, backend_preference);
    Ok(())
}

/// Host へ接続済みの状態から UI の Session 一式を組み立てる。
///
/// Workspace 切替後にここで Root を作り直すため、Web 接続情報の供給元も
/// ここで設定し、切替後も接続ページを表示できるようにする。
pub(crate) fn host_sessions() -> Result<(EditorSession, DesktopServices), String> {
    let backend = Arc::new(desktop_client::web_host::WebBackend);
    let workbench_watch = desktop_client::WorkbenchWatch::new();
    desktop_client::web_host::bind_workbench_watch(workbench_watch.clone());
    let root = PathBuf::from(desktop_client::web_host::ROOT);
    let mut session = EditorSession::new_empty(
        backend.clone(),
        backend.clone(),
        backend.clone(),
        backend.clone(),
    );
    session
        .open_workspace(root.clone())
        .map_err(|error| error.to_string())?;
    let conversation = ConversationSession::new(backend.clone(), session.snapshot());
    if let Some(snapshot) = desktop_client::web_host::restore_snapshot(root) {
        session
            .restore_snapshot(snapshot)
            .map_err(|error| error.to_string())?;
    } else if let Some(path) = desktop_client::web_host::initial_path() {
        let _ = session.open_path(path);
    }
    let settings = SettingsSession::load(backend.clone()).map_err(|error| error.to_string())?;
    if let Err(error) = desktop_client::web_host::bind_extension_contributions(&settings) {
        web_sys::console::warn_1(&format!("拡張宣言を登録できません: {error}").into());
    }
    let terminal: Arc<dyn TerminalBackend> =
        Arc::new(desktop_client::web_host::ExtensionTerminalBackend);
    let mut services = DesktopServices::new(
        TaskSession::new(backend.clone()),
        GitSession::new(backend.clone()),
        TerminalSession::new(terminal),
        WorkspaceSearchSession::new(backend.clone()),
        conversation,
        settings,
    )
    .with_extension_terminal(true)
    // Host から確定した Workbench を UI へ live 反映する。
    .with_workbench_watch(workbench_watch);
    // 表示用の Workspace 名と切替候補は既存の ConnectionInfo をそのまま使う。
    if let Some(info) = desktop_client::web_host::connection_info() {
        services = services.with_connection_identity(desktop_ui::ConnectionIdentity {
            host_name: Some(info.host_name),
            host_id: info.host_id,
            workspace_name: Some(info.workspace_name),
            workspace_id: Some(info.workspace_id),
            can_switch: info.can_switch,
            workspaces: info
                .workspaces
                .into_iter()
                .map(|workspace| desktop_ui::WorkspaceOption {
                    id: workspace.id,
                    name: workspace.name,
                })
                .collect(),
        });
    }
    // 接続側が受けた共有 view state を、UI と同じ watch で適用する。
    services = services.with_session_view(desktop_client::SessionViewHandle::new(
        desktop_client::web_host::session_view_watch(),
    ));
    if let Some(task) = requested_task() {
        services = services.with_initial_task(task);
    }
    // 設定の接続ページは、このページ自身と接続した Host URL から作る。
    // Workspace 切替で Root を作り直す経路も同じ入口を通るため、ここで設定する。
    let services = services.with_web_access(web_access);
    Ok((session, services))
}

fn launch_host(backend_preference: &str) -> Result<(), String> {
    let (session, services) = host_sessions()?;
    run(session, services, backend_preference);
    Ok(())
}

fn run(session: EditorSession, services: DesktopServices, backend_preference: &str) {
    let handle = crate::startup::run_web(
        session,
        services,
        InitialView::default(),
        desktop_ui::web_fonts(),
        backend_preference,
        || READY.with(|ready| ready.set(true)),
    );
    APPLICATION.with(|application| *application.borrow_mut() = Some(handle));
}
