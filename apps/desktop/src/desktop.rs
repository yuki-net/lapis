//! Desktop（ネイティブ window）の起動 entry。

use client_state::EditorSession;
use client_ui::{DesktopServices, InitialView};

/// Desktop のイベントループを開始し、最後の Window が閉じた後に終了する。
pub fn run(session: EditorSession, services: DesktopServices, initial_view: InitialView) {
    #[cfg(target_os = "windows")]
    crate::window_platform::install();
    client_ui::init_tracing();
    client_ui::desktop_application().run(move |cx| {
        client_ui::initialize(cx, &services);
        client_ui::open_desktop_window(session, services, initial_view, cx);
        client_ui::on_last_window_closed(cx);
    });
}
