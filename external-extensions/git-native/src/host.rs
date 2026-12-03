//! native ABI の Host 側関数表を安全に包む呼び出し口。

use protocol_extension_api::{ByteView, HostApiV1, MAX_MESSAGE_BYTES, OwnedBytes, STATUS_OK};
use serde_json::Value;

/// Host の能力呼び出し。dispatch と同じスレッドから同期で呼ぶ。
#[derive(Clone, Copy)]
pub(crate) struct Host {
    api: HostApiV1,
}

impl Host {
    pub(crate) fn new(api: HostApiV1) -> Result<Self, String> {
        if api.call.is_none() || api.release.is_none() {
            return Err("incomplete Host ABI".into());
        }
        Ok(Self { api })
    }

    pub(crate) fn call(&self, method: &str, payload: Value) -> Result<Value, String> {
        let bytes = serde_json::to_vec(&payload).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err("host request too large".into());
        }
        let mut output = OwnedBytes::EMPTY;
        let status = unsafe {
            self.api.call.ok_or("host call unavailable")?(
                self.api.context,
                ByteView::from_bytes(method.as_bytes()),
                ByteView::from_bytes(&bytes),
                &mut output,
            )
        };
        let result = unsafe { copy_output(output) };
        unsafe { self.api.release.ok_or("host release unavailable")?(self.api.context, output) };
        let result = result?;
        if status != STATUS_OK {
            return Err(String::from_utf8_lossy(&result).into_owned());
        }
        serde_json::from_slice(&result).map_err(|_| "invalid Host result".into())
    }
}

/// ABI の呼び出し元は有効な領域を渡す。長さと null の組み合わせは境界で検証する。
unsafe fn copy_output(value: OwnedBytes) -> Result<Vec<u8>, String> {
    if value.len > MAX_MESSAGE_BYTES || (value.len == 0) != value.ptr.is_null() {
        return Err("invalid ABI output".into());
    }
    if value.len == 0 {
        return Ok(Vec::new());
    }
    Ok(unsafe { std::slice::from_raw_parts(value.ptr, value.len) }.to_vec())
}
