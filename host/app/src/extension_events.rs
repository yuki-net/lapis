//! 拡張プロセスと Host の間のイベント経路。
//!
//! 拡張は wire の Client ではなく dispatch channel で Host と通信するため、
//! 汎用イベントの発行と Workspace 監視の購読は broker 呼び出しとして受け、
//! 対応する wire の entry point（`host.extensions.event` と runtime の監視購読）へ
//! 受け渡す。Host → 拡張の監視通知は supervisor の `snowfairy.system.workspace_event`
//! dispatch として送る。

use std::sync::{Arc, OnceLock};

use host_extension_runtime::InvocationContext;
use host_extension_runtime::supervisor::{HostCallHandler, WatchEventQueue, push_watch_event};
use host_runtime::{BackendService, BackendServiceError};
use protocol_wire::WorkspaceId;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::extensions::HostExtensions;

/// 拡張が Client へ汎用イベントを発行する broker 呼び出し。
pub(crate) const PUBLISH_EVENT_METHOD: &str = "extension.event.v1.publish";
/// 拡張が Workspace の監視購読を開始する broker 呼び出し。
pub(crate) const WATCH_SUBSCRIBE_METHOD: &str = "workspace.watch.v1.subscribe";
/// 拡張が Workspace の監視購読を解除する broker 呼び出し。
pub(crate) const WATCH_UNSUBSCRIBE_METHOD: &str = "workspace.watch.v1.unsubscribe";

/// broker 呼び出しの topic の上限。wire 側の検証と同じ長さ。
const MAX_TOPIC_BYTES: usize = 256;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishEvent {
    workspace_id: String,
    topic: String,
    payload: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchSubscribe {
    workspace_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchUnsubscribe {}

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|_| "invalid extension request".to_owned())
}

fn service_error(error: BackendServiceError) -> String {
    match error {
        BackendServiceError::State(error) => error.to_string(),
        other => other.to_string(),
    }
}

/// 拡張プロセスからのイベント発行・監視購読の broker。
pub(crate) struct ExtensionEventHub {
    service: BackendService,
    extensions: Arc<HostExtensions>,
    /// 監督スレッドへ監視通知を渡す queue。supervisor 起動後に確定する。
    watch_events: Arc<OnceLock<WatchEventQueue>>,
}

impl ExtensionEventHub {
    pub(crate) fn new(
        service: BackendService,
        extensions: Arc<HostExtensions>,
        watch_events: Arc<OnceLock<WatchEventQueue>>,
    ) -> Self {
        Self {
            service,
            extensions,
            watch_events,
        }
    }

    pub(crate) fn handles(method: &str) -> bool {
        matches!(
            method,
            PUBLISH_EVENT_METHOD | WATCH_SUBSCRIBE_METHOD | WATCH_UNSUBSCRIBE_METHOD
        )
    }

    /// 呼び出し元が実行中の（導入済み・有効化済みの）拡張であることを確認する。
    fn require_running(&self, extension: &str) -> Result<(), String> {
        if self.extensions.declares_dispatch(extension)? {
            Ok(())
        } else {
            Err("拡張が dispatch 契約を宣言していません".into())
        }
    }

    /// 拡張の発行した汎用イベントを Workspace の購読 Session へ配信する。
    ///
    /// extension_id は呼び出し元の拡張に固定し、他の拡張へのなりすましを防ぐ。
    fn publish(&self, extension: &str, payload: Value) -> Result<Value, String> {
        self.require_running(extension)?;
        let request: PublishEvent = parse(payload)?;
        let workspace_id = WorkspaceId::try_new(&request.workspace_id)
            .map_err(|_| "invalid workspace id".to_owned())?;
        if request.topic.is_empty() || request.topic.len() > MAX_TOPIC_BYTES {
            return Err("invalid extension event topic".to_owned());
        }
        let payload = protocol_wire::ExtensionEventPayload::try_new(request.payload)
            .map_err(|error| error.to_string())?;
        let sequence = self
            .service
            .publish_extension_event(workspace_id, extension.to_owned(), &request.topic, payload)
            .map_err(service_error)?;
        Ok(json!({ "event_sequence": sequence.value() }))
    }

    /// Workspace の監視購読を登録し、以後の通知を拡張の event stream へ転送する。
    ///
    /// 実接続の dispatch 経由の呼び出しでは、購読先を呼び出し元 session の
    /// Workspace に制限する。購読時に runtime から初期 burst が届く。
    fn subscribe_watch(
        &self,
        extension: &str,
        payload: Value,
        context: Option<&InvocationContext>,
    ) -> Result<Value, String> {
        self.require_running(extension)?;
        let request: WatchSubscribe = parse(payload)?;
        if let Some(context) = context
            && context.workspace != "host"
            && context.workspace != request.workspace_id
        {
            return Err("workspace does not match the invoking session".into());
        }
        let workspace_id = WorkspaceId::try_new(&request.workspace_id)
            .map_err(|_| "invalid workspace id".to_owned())?;
        let receiver = self
            .service
            .subscribe_extension_watch(extension, workspace_id)
            .map_err(service_error)?;
        let queue = self
            .watch_events
            .get()
            .ok_or("拡張ホストが停止しています")?
            .clone();
        let extension_id = extension.to_owned();
        let workspace = request.workspace_id.clone();
        std::thread::Builder::new()
            .name("snowfairy-extension-watch".to_owned())
            .spawn(move || {
                // 購読が解除されるか service が終わると channel が切れて終了する。
                while let Ok(event) = receiver.recv() {
                    let Ok(body) = serde_json::to_value(&event.body) else {
                        break;
                    };
                    let Ok(payload) = serde_json::to_string(&json!({
                        "workspace_id": workspace,
                        "event": body,
                    })) else {
                        break;
                    };
                    push_watch_event(&queue, &extension_id, payload);
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(json!({ "workspace_id": request.workspace_id }))
    }

    fn unsubscribe_watch(&self, extension: &str, payload: Value) -> Result<Value, String> {
        self.require_running(extension)?;
        let _: WatchUnsubscribe = parse(payload)?;
        self.service
            .unsubscribe_extension_watch(extension)
            .map_err(service_error)?;
        Ok(Value::Null)
    }
}

impl HostCallHandler for ExtensionEventHub {
    fn call(&self, extension: &str, method: &str, payload: Value) -> Result<Value, String> {
        match method {
            PUBLISH_EVENT_METHOD => self.publish(extension, payload),
            WATCH_SUBSCRIBE_METHOD => self.subscribe_watch(extension, payload, None),
            WATCH_UNSUBSCRIBE_METHOD => self.unsubscribe_watch(extension, payload),
            _ => Err("unknown Host capability".into()),
        }
    }

    fn call_in_context(
        &self,
        extension: &str,
        method: &str,
        payload: Value,
        context: Option<&InvocationContext>,
    ) -> Result<Value, String> {
        if method == WATCH_SUBSCRIBE_METHOD {
            return self.subscribe_watch(extension, payload, context);
        }
        self.call(extension, method, payload)
    }
}

/// 拡張ホストの broker 呼び出しを、この module のイベント経路と
/// （Windows では）PTY 能力へ振り分ける。
pub(crate) struct ExtensionHostCalls {
    hub: Arc<ExtensionEventHub>,
    #[cfg(windows)]
    pty: Arc<crate::extension_pty::PtyBroker>,
}

impl ExtensionHostCalls {
    pub(crate) fn new(
        hub: Arc<ExtensionEventHub>,
        #[cfg(windows)] pty: Arc<crate::extension_pty::PtyBroker>,
    ) -> Self {
        Self {
            hub,
            #[cfg(windows)]
            pty,
        }
    }
}

impl HostCallHandler for ExtensionHostCalls {
    fn call(&self, extension: &str, method: &str, payload: Value) -> Result<Value, String> {
        if ExtensionEventHub::handles(method) {
            return self.hub.call(extension, method, payload);
        }
        #[cfg(windows)]
        return self.pty.call(extension, method, payload);
        #[cfg(not(windows))]
        Err(format!("unknown Host capability: {method}"))
    }

    fn call_in_context(
        &self,
        extension: &str,
        method: &str,
        payload: Value,
        context: Option<&InvocationContext>,
    ) -> Result<Value, String> {
        if ExtensionEventHub::handles(method) {
            return self
                .hub
                .call_in_context(extension, method, payload, context);
        }
        #[cfg(windows)]
        return self
            .pty
            .call_in_context(extension, method, payload, context);
        #[cfg(not(windows))]
        Err(format!("unknown Host capability: {method}"))
    }

    fn release(&self, extension: Option<&str>) {
        #[cfg(windows)]
        self.pty.release(extension);
        #[cfg(not(windows))]
        let _ = extension;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_method_names_are_stable() {
        assert!(ExtensionEventHub::handles(PUBLISH_EVENT_METHOD));
        assert!(ExtensionEventHub::handles(WATCH_SUBSCRIBE_METHOD));
        assert!(ExtensionEventHub::handles(WATCH_UNSUBSCRIBE_METHOD));
        assert!(!ExtensionEventHub::handles("pty.v1.spawn"));
    }

    #[test]
    fn publish_payload_is_validated_before_reaching_the_service() {
        let workspace = WorkspaceId::try_new("workspace-1").unwrap();
        let request = json!({
            "workspace_id": workspace.as_str(),
            "topic": "status.changed",
            "payload": {"blob": "x".repeat(protocol_wire::MAX_EXTENSION_EVENT_PAYLOAD_BYTES)},
        });
        let parsed: PublishEvent = serde_json::from_value(request).unwrap();
        assert!(
            protocol_wire::ExtensionEventPayload::try_new(parsed.payload).is_err(),
            "上限超過は broker 呼び出しの段階で拒否する"
        );
        assert!(
            serde_json::from_value::<PublishEvent>(json!({
                "workspace_id": workspace.as_str(),
                "topic": "status.changed",
                "payload": {},
                "session": "forged",
            }))
            .is_err()
        );
        assert!(WorkspaceId::try_new("x".repeat(129)).is_err());
    }
}
