//! Desktop window の初期 bounds と title bar。

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, size};

/// Returns centered 1440 by 900 logical-pixel bounds with a transparent Desktop title bar.
pub(crate) fn window_options(cx: &App) -> WindowOptions {
    window_options_with_title(
        cx,
        protocol_types::app_identity::DESKTOP
            .display_name
            .to_owned(),
    )
}

/// メインウィンドウだけ、開いている Workspace を短い形式でタイトルに出す。
pub(crate) fn window_options_with_title(cx: &App, title: String) -> WindowOptions {
    let bounds = Bounds::centered(
        None,
        size(
            client_ui_kit::tokens::size::DEFAULT_WINDOW_WIDTH,
            client_ui_kit::tokens::size::DEFAULT_WINDOW_HEIGHT,
        ),
        cx,
    );
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}
