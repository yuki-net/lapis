//! 機能が所有する外部 Resource を、Layout が中身を知らずに保存・復元するための契約。
//!
//! Terminal のようにタブが Host 上の Resource を参照する機能は、Resource の意味
//! （cwd・サイズ・操作権など）を自分だけが知っている。Shell は保存用の値をそのまま
//! 運び、復元時に所有機能が `kind` で自分の型へ戻す。

use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// Layout が保持する Resource の保存用サマリー。
///
/// `kind` は所有機能が決める安定した識別子で、`payload` の形はその機能の契約に従う。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersistedResource {
    pub kind: String,
    pub payload: serde_json::Value,
}

impl PersistedResource {
    /// 所有機能の値を保存用の形へ変換する。
    pub fn new<T: Serialize>(
        kind: impl Into<String>,
        value: &T,
    ) -> Result<Self, serde_json::Error> {
        Ok(Self {
            kind: kind.into(),
            payload: serde_json::to_value(value)?,
        })
    }

    /// 自分の `kind` のときだけ、所有機能の型へ戻す。
    pub fn decode<T: DeserializeOwned>(&self, kind: &str) -> Option<T> {
        if self.kind != kind {
            return None;
        }
        serde_json::from_value(self.payload.clone()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Summary {
        id: String,
        columns: u16,
    }

    #[test]
    fn round_trips_only_the_owner_kind() {
        let summary = Summary {
            id: "terminal-1".into(),
            columns: 80,
        };
        let resource = PersistedResource::new("terminal", &summary).unwrap();
        assert_eq!(resource.decode::<Summary>("terminal"), Some(summary));
        assert_eq!(resource.decode::<Summary>("other"), None);
    }

    #[test]
    fn decode_rejects_a_payload_that_does_not_match_the_type() {
        let resource = PersistedResource {
            kind: "terminal".into(),
            payload: serde_json::json!({ "id": 1 }),
        };
        assert_eq!(resource.decode::<Summary>("terminal"), None);
    }
}
