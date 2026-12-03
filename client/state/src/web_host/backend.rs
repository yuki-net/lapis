//! Web の同期 Client 型と、接続状態への共通アクセス。

use std::cell::Cell;

use protocol_types::document::DocumentError;

use super::session::{BACKEND, BackendState, SWITCHING};
use crate::web_switch;

/// UIへ渡す同期Client。状態はthread_localにあるため、この型自体は空。
#[derive(Clone, Copy)]
pub struct WebBackend;

/// 切替中に未保存の変更を失わせないため、変更系の要求を呼び出し元へ返す。
pub(super) fn ensure_mutation_allowed() -> Result<(), DocumentError> {
    web_switch::ensure_not_switching(SWITCHING.with(Cell::get)).map_err(DocumentError::io)
}

impl WebBackend {
    pub(super) fn with<T>(
        self,
        operation: impl FnOnce(&mut BackendState) -> T,
    ) -> Result<T, String> {
        BACKEND.with(|backend| {
            let mut backend = backend.borrow_mut();
            let state = backend.as_mut().ok_or("Hostに接続していません")?;
            Ok(operation(state))
        })
    }
}
