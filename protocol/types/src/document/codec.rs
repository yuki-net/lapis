use super::error::{DocumentError, DocumentErrorKind};
use super::model::Encoding;

pub(super) fn decode_text(bytes: &[u8]) -> Result<(String, Encoding), DocumentError> {
    if let Some(content) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8(content.to_vec())
            .map(|text| (text, Encoding::Utf8Bom))
            .map_err(|error| {
                DocumentError::new(DocumentErrorKind::InvalidEncoding, error.to_string())
            });
    }
    if let Some(content) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return decode_utf16(content, true).map(|text| (text, Encoding::Utf16Le));
    }
    if let Some(content) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return decode_utf16(content, false).map(|text| (text, Encoding::Utf16Be));
    }
    String::from_utf8(bytes.to_vec())
        .map(|text| (text, Encoding::Utf8))
        .map_err(|error| DocumentError::new(DocumentErrorKind::InvalidEncoding, error.to_string()))
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> Result<String, DocumentError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(DocumentError::new(
            DocumentErrorKind::InvalidEncoding,
            "UTF-16ファイルのbyte数が奇数です",
        ));
    }
    let units = bytes.chunks_exact(2).map(|pair| {
        let value = [pair[0], pair[1]];
        if little_endian {
            u16::from_le_bytes(value)
        } else {
            u16::from_be_bytes(value)
        }
    });
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .map_err(|error| DocumentError::new(DocumentErrorKind::InvalidEncoding, error.to_string()))
}

pub(super) fn encode_text(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => [0xef, 0xbb, 0xbf]
            .into_iter()
            .chain(text.as_bytes().iter().copied())
            .collect(),
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let mut bytes = if encoding == Encoding::Utf16Le {
                vec![0xff, 0xfe]
            } else {
                vec![0xfe, 0xff]
            };
            for unit in text.encode_utf16() {
                let pair = if encoding == Encoding::Utf16Le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                bytes.extend_from_slice(&pair);
            }
            bytes
        }
    }
}
