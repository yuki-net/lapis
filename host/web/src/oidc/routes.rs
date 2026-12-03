use axum::{
    extract::{Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
};
use protocol_types::app_identity::WEB;
use serde::Deserialize;

use crate::AppState;

/// `/auth/oidc/start`。OIDC が未設定なら 404 を返す。
pub async fn start(State(state): State<AppState>) -> Response {
    let Some(broker) = state.oidc.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match broker.start() {
        Ok(url) => redirect(&url),
        Err(error) => {
            eprintln!("OIDC login を開始できません: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

pub(super) fn redirect(url: &str) -> Response {
    let mut response = Redirect::temporary(url).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// `/auth/oidc/callback`。code を ID Token と交換し、opener へ postMessage する。
pub async fn callback(State(app): State<AppState>, Query(query): Query<CallbackQuery>) -> Response {
    let Some(broker) = app.oidc.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(state) = query.state.filter(|value| !value.is_empty()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let verifier = match broker.take_pending(&state) {
        Ok(verifier) => verifier,
        Err(error) => {
            eprintln!("OIDC callback を拒否しました: {error}");
            return StatusCode::BAD_REQUEST.into_response();
        }
    };
    if query.error.is_some() {
        eprintln!("OIDC callback が IdP エラーを返しました");
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(code) = query.code.filter(|value| !value.is_empty()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match broker.exchange(&code, &verifier).await {
        Ok(id_token) => completion_page(&app.oidc_origin, &id_token),
        Err(error) => {
            eprintln!("OIDC token 交換に失敗しました: {error}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

/// ログイン完了ページ。ID Token は URL やログへ出さず、opener への message だけで渡す。
pub(super) fn completion_page(origin: &str, id_token: &str) -> Response {
    let (id_token, origin) = (json_for_script(id_token), json_for_script(origin));
    let title = WEB.display_name;
    let body = format!(
        r#"<!doctype html>
<html lang="ja">
<head>
<meta charset="utf-8">
<meta name="referrer" content="no-referrer">
<title>{title} ログイン</title>
</head>
<body>
<p>ログインが完了しました。このウィンドウは自動的に閉じます。</p>
<script>
(() => {{
  const payload = {{ type: "snowfairy.oidc", idToken: {id_token} }};
  if (window.opener) {{
    window.opener.postMessage(payload, {origin});
    window.close();
  }}
}})();
</script>
</body>
</html>
"#
    );
    let mut response = Html(body).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}

/// JSON 文字列を script 要素へ埋め込める形にする。
pub(super) fn json_for_script(value: &str) -> String {
    serde_json::to_string(value)
        .unwrap_or_else(|_| "\"\"".to_owned())
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
}
