use crate::editor_core::DocumentId;
use serde::{Deserialize, Deserializer, Serialize};

/// Panelに置かれたタブが参照するResource。Viewの所有権は持たない。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TabRef {
    Document {
        id: DocumentId,
    },
    /// 外部 Resource を参照するタブ。`view` は参照する View の種類で、Resource の
    /// 解決と寿命はその View を宣言した機能が所有する。
    Resource {
        view: Option<String>,
        id: String,
    },
    /// ViewInstanceId。同じViewを複数開いても個体を区別できる。
    View {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        view: Option<String>,
    },
}

impl TabRef {
    pub(super) fn same_identity(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::View { id: a, view: av }, Self::View { id: b, view: bv }) => {
                a == b && (av.is_none() || bv.is_none() || av == bv)
            }
            _ => self == other,
        }
    }
    /// 旧形式の文字列を読み、現在の参照へ変換する。
    pub fn from_legacy(value: &str) -> Option<Self> {
        if let Some(id) = value.strip_prefix("document:") {
            return (!id.is_empty()).then(|| Self::Document {
                id: DocumentId::new(id),
            });
        }
        let (_, instance) = value.strip_prefix("tool:")?.split_once(':')?;
        (!instance.is_empty()).then(|| Self::View {
            id: instance.to_owned(),
            view: None,
        })
    }

    /// Terminal タブとして保存された旧形式の Resource ID。読み込み時だけ使う。
    pub fn legacy_terminal_id(&self) -> Option<&str> {
        match self {
            Self::Resource { id, view } if view.is_none() => Some(id),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for TabRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Encoded {
            Legacy(String),
            Current {
                kind: String,
                id: String,
                #[serde(default)]
                view: Option<String>,
            },
        }

        match Encoded::deserialize(deserializer)? {
            Encoded::Legacy(value) => {
                Self::from_legacy(&value).ok_or_else(|| serde::de::Error::custom("不正なタブ参照"))
            }
            Encoded::Current { kind, id, view } => match kind.as_str() {
                "document" if !id.is_empty() => Ok(Self::Document {
                    id: DocumentId::new(id),
                }),
                // 旧形式の terminal タブは View 未指定の外部 Resource として読む。
                "terminal" if !id.is_empty() => Ok(Self::Resource { view: None, id }),
                "resource" if !id.is_empty() => Ok(Self::Resource { view, id }),
                "view" if !id.is_empty() && view.as_ref().is_none_or(|view| !view.is_empty()) => {
                    Ok(Self::View { id, view })
                }
                _ => Err(serde::de::Error::custom("不正なタブ参照")),
            },
        }
    }
}
