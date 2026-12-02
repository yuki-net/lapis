mod codec;
mod connection;
mod content;
mod error;
mod model;
#[cfg(test)]
mod tests;

pub use crate::text::{Position, TextRange};
pub use connection::{DocumentCache, DocumentConnection, DocumentSubscription};
pub use content::Document;
pub use error::{DocumentError, DocumentErrorKind, DocumentRepository};
pub use model::{Encoding, ExternalChange, FileData, FileFingerprint, Revision};
