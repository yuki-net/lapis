//! Web の起動処理（GPUI Web backend と初期 window）。

use client_state::EditorSession;
use client_ui::{DesktopServices, InitialView};
use gpui::Application;

pub fn run_web(
    session: EditorSession,
    services: DesktopServices,
    initial_view: InitialView,
    fonts: Vec<std::borrow::Cow<'static, [u8]>>,
    backend: &str,
    on_ready: fn(),
) -> gpui::ApplicationHandle {
    gpui_platform::web_init();
    let preference = match backend {
        "webgl" => gpui_web::WebBackendPreference::WebGl,
        "webgpu" => gpui_web::WebBackendPreference::WebGpu,
        _ => gpui_web::WebBackendPreference::Auto,
    };
    let platform = std::rc::Rc::new(gpui_web::WebPlatform::new_with_backend_and_font_fallback(
        false,
        preference,
        gpui_web::CanvasFontFallback::EmojiAndCjk,
    ));
    let http_client = std::sync::Arc::new(platform.fetch_http_client());
    Application::with_platform(platform)
        .with_http_client(http_client)
        .with_assets(client_ui::application_assets())
        .run_embedded(move |cx| {
            client_ui::boot(session, services, initial_view, fonts, on_ready, cx);
        })
}
