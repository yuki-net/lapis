//! `git.v1.*` dispatch の入力検証。workspace は ABI の invocation context を正とする。

use serde_json::Value;

use crate::{GitExtension, ops};

impl GitExtension {
    pub(crate) fn dispatch(
        &mut self,
        operation: &str,
        payload: &str,
        workspace: &str,
    ) -> Result<String, String> {
        let mut payload: Value =
            serde_json::from_str(payload).map_err(|_| "invalid payload".to_owned())?;
        // git.v1.* の workspace は Host が ABI の invocation context で渡す値を使う。
        // Client が payload に書いた workspace_id は信用しない。
        if operation.starts_with("git.v1.") {
            let fields = payload
                .as_object_mut()
                .ok_or_else(|| "invalid payload".to_owned())?;
            fields.insert("workspace_id".into(), workspace.into());
        }
        let result = ops::handle(&mut self.state, operation, &payload)?;
        serde_json::to_string(&result).map_err(|error| error.to_string())
    }
}
