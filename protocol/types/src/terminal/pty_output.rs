//! 拡張が貸し出す PTY の出力を、Client の描画器が読むための DTO。
//!
//! 転送は `protocol/wire` の `TerminalRequest` が行う。ここに置くのは描画器が
//! 受け取る形だけで、操作名は持たない。

use serde::{Deserialize, Serialize};

pub const MAX_READ_BYTES: u32 = 8 * 1024;
pub const MAX_READ_WAIT_MS: u32 = 1_000;

/// PTY の実装系。改行と制御シーケンスの解釈が変わる。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PtyFlavor {
    Conpty,
    Posix,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadRequest {
    pub id: String,
    pub offset: u64,
    pub max_bytes: u32,
    pub timeout_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    pub code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadResponse {
    pub bytes: Vec<u8>,
    pub next: u64,
    pub lost_before: Option<u64>,
    pub exit: Option<Exit>,
    pub read_error: Option<String>,
    pub write_error: Option<String>,
    #[serde(default)]
    pub owner: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_defaults_and_unknown_fields_are_checked() {
        assert!(
            serde_json::from_str::<ReadRequest>(
                r#"{"id":"terminal-1","offset":0,"max_bytes":8,"timeout_ms":1,"unknown":true}"#
            )
            .is_err()
        );
    }

    #[test]
    fn exit_without_code_is_distinct_from_a_running_session() {
        let output = ReadResponse {
            bytes: vec![],
            next: 0,
            lost_before: None,
            exit: Some(Exit { code: None }),
            read_error: None,
            write_error: None,
            owner: None,
        };
        let value = serde_json::to_value(&output).unwrap();
        assert_eq!(value["exit"], serde_json::json!({ "code": null }));
        assert_eq!(
            serde_json::from_value::<ReadResponse>(value).unwrap(),
            output
        );
    }
}
