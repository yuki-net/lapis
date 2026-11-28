/// Workspace の view state 共有のハンドル。Desktop は購読 session、Web は watch。
#[cfg(not(target_family = "wasm"))]
pub type SessionViewHandle = std::sync::Arc<desktop_client::SessionViewSync>;
#[cfg(target_family = "wasm")]
pub type SessionViewHandle = desktop_client::SessionViewWatch;
