use std::{error::Error, fmt};

use serde::{Deserialize, Serialize};

use crate::{DocumentId, Revision, WorkspaceId, WorkspaceRelativePath};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// Document の文字 encoding。
pub enum DocumentEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

impl From<::protocol_types::document::Encoding> for DocumentEncoding {
    fn from(encoding: ::protocol_types::document::Encoding) -> Self {
        match encoding {
            ::protocol_types::document::Encoding::Utf8 => Self::Utf8,
            ::protocol_types::document::Encoding::Utf8Bom => Self::Utf8Bom,
            ::protocol_types::document::Encoding::Utf16Le => Self::Utf16Le,
            ::protocol_types::document::Encoding::Utf16Be => Self::Utf16Be,
        }
    }
}

impl From<DocumentEncoding> for ::protocol_types::document::Encoding {
    fn from(encoding: DocumentEncoding) -> Self {
        match encoding {
            DocumentEncoding::Utf8 => Self::Utf8,
            DocumentEncoding::Utf8Bom => Self::Utf8Bom,
            DocumentEncoding::Utf16Le => Self::Utf16Le,
            DocumentEncoding::Utf16Be => Self::Utf16Be,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document の内容と未保存状態。
pub struct DocumentSnapshot {
    pub document_id: DocumentId,
    pub workspace_id: WorkspaceId,
    pub path: Option<WorkspaceRelativePath>,
    pub content: String,
    pub encoding: DocumentEncoding,
    pub revision: Revision,
    pub dirty: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub external_change: DocumentExternalChange,
    /// 編集を許可する Session。`None` は未所有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<crate::SessionId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// 外部変更と保存内容の関係。
pub enum DocumentExternalChange {
    Unchanged,
    Modified,
    Deleted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document の状態だけを取得する。
pub struct DocumentInspectRequest {
    pub document_id: DocumentId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 未保存 Document を別 path へ移す。
pub struct DocumentRelocateRequest {
    pub document_id: DocumentId,
    pub destination_workspace: WorkspaceId,
    pub base_revision: Revision,
    pub path: WorkspaceRelativePath,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 無題 Document を作る。
pub struct DocumentUntitledRequest {
    pub workspace_id: WorkspaceId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document を別 path へ保存する。
pub struct DocumentSaveAsRequest {
    pub document_id: DocumentId,
    pub base_revision: Revision,
    pub path: WorkspaceRelativePath,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
/// 1つの範囲置換。
pub struct DocumentTextEdit {
    start_char: u64,
    end_char: u64,
    replacement: String,
}

impl DocumentTextEdit {
    pub fn try_new(
        start_char: u64,
        end_char: u64,
        replacement: impl Into<String>,
    ) -> Result<Self, InvalidDocumentTextEdit> {
        if start_char > end_char {
            return Err(InvalidDocumentTextEdit);
        }
        Ok(Self {
            start_char,
            end_char,
            replacement: replacement.into(),
        })
    }

    pub const fn start_char(&self) -> u64 {
        self.start_char
    }

    pub const fn end_char(&self) -> u64 {
        self.end_char
    }

    pub fn replacement(&self) -> &str {
        &self.replacement
    }
}

#[derive(Deserialize)]
struct UncheckedDocumentTextEdit {
    start_char: u64,
    end_char: u64,
    replacement: String,
}

impl<'de> Deserialize<'de> for DocumentTextEdit {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = UncheckedDocumentTextEdit::deserialize(deserializer)?;
        Self::try_new(value.start_char, value.end_char, value.replacement)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 範囲が不正、または置換が空。
pub struct InvalidDocumentTextEdit;

impl fmt::Display for InvalidDocumentTextEdit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("document edit start must not exceed end")
    }
}

impl Error for InvalidDocumentTextEdit {}

const MAX_EDITS_PER_TRANSACTION: usize = 128;

/// `base_revision`のUnicode scalar indexを基準に、start昇順で表す編集群。
/// rangeは重複不可、隣接可。backendは末尾から適用してindex shiftを避ける。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
/// 順序付きで重複しない編集の集合。
pub struct DocumentTransaction(Vec<DocumentTextEdit>);

impl DocumentTransaction {
    pub fn try_new(edits: Vec<DocumentTextEdit>) -> Result<Self, InvalidDocumentTransaction> {
        if edits.is_empty() || edits.len() > MAX_EDITS_PER_TRANSACTION {
            return Err(InvalidDocumentTransaction);
        }
        if edits
            .iter()
            .any(|edit| edit.start_char == edit.end_char && edit.replacement.is_empty())
        {
            return Err(InvalidDocumentTransaction);
        }
        if edits.windows(2).any(|pair| {
            pair[0].start_char >= pair[1].start_char || pair[0].end_char > pair[1].start_char
        }) {
            return Err(InvalidDocumentTransaction);
        }
        Ok(Self(edits))
    }

    pub fn edits(&self) -> &[DocumentTextEdit] {
        &self.0
    }
}

impl<'de> Deserialize<'de> for DocumentTransaction {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::try_new(Vec::<DocumentTextEdit>::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// 編集の順序・重複・空が不正。
pub struct InvalidDocumentTransaction;

impl fmt::Display for InvalidDocumentTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .write_str("document transaction must contain 1 to 128 ordered, non-overlapping edits")
    }
}

impl Error for InvalidDocumentTransaction {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 既存 file を開く。
pub struct DocumentOpenRequest {
    pub workspace_id: WorkspaceId,
    pub path: WorkspaceRelativePath,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 新規 file を作って開く。
pub struct DocumentCreateRequest {
    pub workspace_id: WorkspaceId,
    pub path: WorkspaceRelativePath,
    pub encoding: DocumentEncoding,
    #[serde(default)]
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 作成した Document の snapshot。
pub struct DocumentCreateResponse {
    pub document: DocumentSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 開いた Document の snapshot。
pub struct DocumentOpenResponse {
    pub document: DocumentSnapshot,
    pub reused: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
/// 編集権の取得・解放を受理したことだけを返す。
pub struct DocumentCommandResponse {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document の編集権を取得する。
pub struct DocumentClaimRequest {
    pub document_id: DocumentId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document の編集権を手放す。
pub struct DocumentReleaseRequest {
    pub document_id: DocumentId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// base revision を指定して編集する。
pub struct DocumentEditRequest {
    pub document_id: DocumentId,
    pub base_revision: Revision,
    pub transaction: DocumentTransaction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 編集後の revision と snapshot。
pub struct DocumentEditResponse {
    pub document_id: DocumentId,
    pub revision: Revision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document を保存する。
pub struct DocumentSaveRequest {
    pub document_id: DocumentId,
    pub base_revision: Revision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 保存後の snapshot。
pub struct DocumentSaveResponse {
    pub document_id: DocumentId,
    pub revision: Revision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// reload / discard の対象 Document。
pub struct DocumentHistoryRequest {
    pub document_id: DocumentId,
    pub base_revision: Revision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 対象 Document の snapshot。
pub struct DocumentHistoryResponse {
    pub document: DocumentSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Document を閉じる。
pub struct DocumentCloseRequest {
    pub document_id: DocumentId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 未保存変更を捨てる。
pub struct DocumentDiscardRequest {
    pub document_id: DocumentId,
    pub base_revision: Revision,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 破棄後の snapshot。
pub struct DocumentDiscardResponse {
    pub document: DocumentSnapshot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 閉じた Document。
pub struct DocumentCloseResponse {
    pub document_id: DocumentId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_edit_rejects_reversed_range_during_deserialization() {
        assert!(DocumentTextEdit::try_new(2, 1, "x").is_err());
        assert!(
            serde_json::from_str::<DocumentTextEdit>(
                r#"{"start_char":2,"end_char":1,"replacement":"x"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn transaction_requires_ordered_non_overlapping_non_empty_edits() {
        let valid = DocumentTransaction::try_new(vec![
            DocumentTextEdit::try_new(0, 1, "a").unwrap(),
            DocumentTextEdit::try_new(1, 2, "b").unwrap(),
        ])
        .unwrap();
        assert_eq!(valid.edits().len(), 2);

        assert!(DocumentTransaction::try_new(Vec::new()).is_err());
        assert!(
            DocumentTransaction::try_new(vec![DocumentTextEdit::try_new(1, 1, "").unwrap()])
                .is_err()
        );
        assert!(
            DocumentTransaction::try_new(vec![
                DocumentTextEdit::try_new(0, 2, "a").unwrap(),
                DocumentTextEdit::try_new(1, 3, "b").unwrap(),
            ])
            .is_err()
        );
    }

    #[test]
    fn document_encoding_round_trips_through_domain_encoding() {
        for encoding in [
            DocumentEncoding::Utf8,
            DocumentEncoding::Utf8Bom,
            DocumentEncoding::Utf16Le,
            DocumentEncoding::Utf16Be,
        ] {
            let domain: ::protocol_types::document::Encoding = encoding.into();
            assert_eq!(DocumentEncoding::from(domain), encoding);
        }
    }
}
