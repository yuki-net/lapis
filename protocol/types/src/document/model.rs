use serde::{Deserialize, Serialize};

/// Document内で単調増加する変更世代。
///
/// wire では u64 として透過する。上限では飽和する。
/// dirty 判定はこの値域に依存しない。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Revision(u64);

impl Revision {
    pub const fn new(number: u64) -> Self {
        Self(number)
    }
    pub const fn number(self) -> u64 {
        self.0
    }

    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFingerprint {
    pub byte_len: u64,
    pub modified_nanos: Option<u128>,
    pub content_hash: u64,
}

impl FileFingerprint {
    pub const fn new(byte_len: u64, modified_nanos: Option<u128>, content_hash: u64) -> Self {
        Self {
            byte_len,
            modified_nanos,
            content_hash,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileData {
    pub bytes: Vec<u8>,
    pub fingerprint: FileFingerprint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalChange {
    Unchanged,
    Modified,
    Deleted,
}
