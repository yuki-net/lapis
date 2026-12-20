//! lapis-crdt: minimal JNI bridge over yrs for Lapis realtime sync.
//!
//! Exposes a small document/text API to Kotlin (class
//! net.yukinet.lapis.shared.crdt.YrsDoc). Wire format is yrs update v1,
//! which is compatible with the Yjs protocol, so a Phase 4 web client
//! (yjs) can interoperate.
//!
//! JNI conventions:
//! - Docs use UTF-16 offsets (OffsetKind::Utf16) so insert/delete indices
//!   from Kotlin (String indices are UTF-16 code units) pass through
//!   unchanged; this also matches Yjs.
//! - Strings cross JNI as UTF-8 byte arrays, not JString: JNI strings use
//!   Modified UTF-8 (surrogate pairs as two 3-byte sequences), which is not
//!   valid UTF-8 and panicked the bridge on emoji.
//! - Every export is wrapped in catch_unwind: a Rust panic must never
//!   unwind across the JNI boundary (UB that crashes the host JVM).

use jni::objects::{JByteArray, JObject};
use jni::sys::{jbyteArray, jboolean, jint, jlong};
use jni::JNIEnv;
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{Doc, GetString, OffsetKind, Options, ReadTxn, StateVector, Text, Transact, Update};

// ---------- core logic (unit-testable without JVM) ----------

/// Docs use UTF-16 offsets so that insert/delete indices coming from Kotlin
/// (String indices are UTF-16 code units) can be passed through unchanged.
/// This also matches Yjs, keeping the wire format interoperable.
fn new_doc() -> Doc {
    Doc::with_options(Options {
        offset_kind: OffsetKind::Utf16,
        ..Default::default()
    })
}

fn core_get_text(doc: &Doc, name: &str) -> String {
    let text = doc.get_or_insert_text(name);
    let txn = doc.transact();
    text.get_string(&txn)
}

fn core_insert(doc: &Doc, name: &str, index: u32, content: &str) {
    let text = doc.get_or_insert_text(name);
    let mut txn = doc.transact_mut();
    text.insert(&mut txn, index, content);
}

fn core_delete(doc: &Doc, name: &str, index: u32, len: u32) {
    let text = doc.get_or_insert_text(name);
    let mut txn = doc.transact_mut();
    text.remove_range(&mut txn, index, len);
}

fn core_encode_state_vector(doc: &Doc) -> Vec<u8> {
    let txn = doc.transact();
    txn.state_vector().encode_v1()
}

/// None when the state vector bytes are malformed (network input).
fn core_encode_update(doc: &Doc, state_vector: &[u8]) -> Option<Vec<u8>> {
    let sv = StateVector::decode_v1(state_vector).ok()?;
    let txn = doc.transact();
    Some(txn.encode_state_as_update_v1(&sv))
}

/// False when the update bytes are malformed (network input).
fn core_apply_update(doc: &Doc, update: &[u8]) -> bool {
    let Ok(u) = Update::decode_v1(update) else {
        return false;
    };
    let mut txn = doc.transact_mut();
    txn.apply_update(u);
    true
}

// ---------- JNI wrappers ----------

unsafe fn doc_from_handle<'a>(handle: jlong) -> Option<&'a Doc> {
    if handle == 0 {
        None
    } else {
        Some(&*(handle as *const Doc))
    }
}

fn bytes_to_string(env: &mut JNIEnv, arr: &JByteArray) -> Result<String, String> {
    let bytes = env.convert_byte_array(arr).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn string_to_jbytes(env: &mut JNIEnv, s: &str) -> Result<jbyteArray, String> {
    let arr = env.byte_array_from_slice(s.as_bytes()).map_err(|e| e.to_string())?;
    Ok(JObject::from(arr).into_raw() as jbyteArray)
}

/// Run an export body without letting a panic unwind across JNI.
/// The default panic hook still prints the message to stderr/logcat.
fn guarded<T>(default: T, f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(default)
}

#[no_mangle]
pub extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeNew(
    _env: JNIEnv,
    _obj: JObject,
) -> jlong {
    let doc = Box::new(new_doc());
    Box::into_raw(doc) as jlong
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeFree(
    _env: JNIEnv,
    _obj: JObject,
    handle: jlong,
) {
    if handle != 0 {
        drop(Box::from_raw(handle as *mut Doc));
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeGetText(
    mut env: JNIEnv,
    _obj: JObject,
    handle: jlong,
    name: JByteArray,
) -> jbyteArray {
    guarded(std::ptr::null_mut(), || {
        let Some(doc) = doc_from_handle(handle) else {
            return std::ptr::null_mut();
        };
        let Ok(name) = bytes_to_string(&mut env, &name) else {
            return std::ptr::null_mut();
        };
        let text = core_get_text(doc, &name);
        string_to_jbytes(&mut env, &text).unwrap_or(std::ptr::null_mut())
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeInsert(
    mut env: JNIEnv,
    _obj: JObject,
    handle: jlong,
    name: JByteArray,
    index: jint,
    content: JByteArray,
) {
    guarded((), || {
        let Some(doc) = doc_from_handle(handle) else {
            return;
        };
        let (Ok(name), Ok(content)) = (
            bytes_to_string(&mut env, &name),
            bytes_to_string(&mut env, &content),
        ) else {
            return;
        };
        core_insert(doc, &name, index as u32, &content);
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeDelete(
    mut env: JNIEnv,
    _obj: JObject,
    handle: jlong,
    name: JByteArray,
    index: jint,
    len: jint,
) {
    guarded((), || {
        let Some(doc) = doc_from_handle(handle) else {
            return;
        };
        let Ok(name) = bytes_to_string(&mut env, &name) else {
            return;
        };
        core_delete(doc, &name, index as u32, len as u32);
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeEncodeStateVector(
    mut env: JNIEnv,
    _obj: JObject,
    handle: jlong,
) -> jbyteArray {
    guarded(std::ptr::null_mut(), || {
        let Some(doc) = doc_from_handle(handle) else {
            return std::ptr::null_mut();
        };
        let bytes = core_encode_state_vector(doc);
        match env.byte_array_from_slice(&bytes) {
            Ok(arr) => JObject::from(arr).into_raw() as jbyteArray,
            Err(_) => std::ptr::null_mut(),
        }
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeEncodeUpdate(
    mut env: JNIEnv,
    _obj: JObject,
    handle: jlong,
    state_vector: JByteArray,
) -> jbyteArray {
    guarded(std::ptr::null_mut(), || {
        let Some(doc) = doc_from_handle(handle) else {
            return std::ptr::null_mut();
        };
        let Ok(sv) = env.convert_byte_array(&state_vector) else {
            return std::ptr::null_mut();
        };
        let Some(bytes) = core_encode_update(doc, &sv) else {
            return std::ptr::null_mut();
        };
        match env.byte_array_from_slice(&bytes) {
            Ok(arr) => JObject::from(arr).into_raw() as jbyteArray,
            Err(_) => std::ptr::null_mut(),
        }
    })
}

#[no_mangle]
pub unsafe extern "system" fn Java_net_yukinet_lapis_shared_crdt_YrsDoc_nativeApplyUpdate(
    mut env: JNIEnv,
    _obj: JObject,
    handle: jlong,
    update: JByteArray,
) -> jboolean {
    guarded(0, || {
        let Some(doc) = doc_from_handle(handle) else {
            return 0;
        };
        let Ok(bytes) = env.convert_byte_array(&update) else {
            return 0;
        };
        if core_apply_update(doc, &bytes) {
            1
        } else {
            0
        }
    })
}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_roundtrip() {
        let doc = new_doc();
        core_insert(&doc, "content", 0, "Hello");
        core_insert(&doc, "content", 5, " World");
        assert_eq!(core_get_text(&doc, "content"), "Hello World");
        core_delete(&doc, "content", 5, 6);
        assert_eq!(core_get_text(&doc, "content"), "Hello");
    }

    #[test]
    fn update_sync_converges() {
        let doc_a = new_doc();
        let doc_b = new_doc();

        core_insert(&doc_a, "content", 0, "Hello");
        let sv_b = core_encode_state_vector(&doc_b);
        let update = core_encode_update(&doc_a, &sv_b).unwrap();
        assert!(core_apply_update(&doc_b, &update));
        assert_eq!(core_get_text(&doc_b, "content"), "Hello");

        // Concurrent edits merge.
        core_insert(&doc_a, "content", 5, "A");
        core_insert(&doc_b, "content", 5, "B");
        let sv_a = core_encode_state_vector(&doc_a);
        let update_b = core_encode_update(&doc_b, &sv_a).unwrap();
        assert!(core_apply_update(&doc_a, &update_b));
        let sv_b2 = core_encode_state_vector(&doc_b);
        let update_a = core_encode_update(&doc_a, &sv_b2).unwrap();
        assert!(core_apply_update(&doc_b, &update_a));

        assert_eq!(core_get_text(&doc_a, "content"), core_get_text(&doc_b, "content"));
    }

    #[test]
    fn offline_edit_merges_on_reconnect() {
        let server = new_doc();
        let client = new_doc();

        // Initial sync.
        core_insert(&server, "content", 0, "base");
        let sv = core_encode_state_vector(&client);
        let update = core_encode_update(&server, &sv).unwrap();
        assert!(core_apply_update(&client, &update));
        assert_eq!(core_get_text(&client, "content"), "base");

        // Client goes offline and edits.
        core_insert(&client, "content", 4, " offline");
        // Server edits meanwhile.
        core_insert(&server, "content", 0, "[s] ");

        // Reconnect: exchange diffs both ways.
        let client_sv = core_encode_state_vector(&client);
        let server_update = core_encode_update(&server, &client_sv).unwrap();
        assert!(core_apply_update(&client, &server_update));

        let server_sv = core_encode_state_vector(&server);
        let client_update = core_encode_update(&client, &server_sv).unwrap();
        assert!(core_apply_update(&server, &client_update));

        assert_eq!(core_get_text(&server, "content"), core_get_text(&client, "content"));
        assert!(core_get_text(&server, "content").contains("offline"));
        assert!(core_get_text(&server, "content").contains("[s]"));
    }

    #[test]
    fn malformed_update_is_rejected() {
        let doc = new_doc();
        assert!(!core_apply_update(&doc, &[0xff, 0x00, 0x13]));
        assert!(!core_apply_update(&doc, &[]));
        assert!(core_encode_update(&doc, &[0xff]).is_none());
        // Doc is untouched and still usable.
        core_insert(&doc, "content", 0, "ok");
        assert_eq!(core_get_text(&doc, "content"), "ok");
    }

    #[test]
    fn utf16_indices_match_kotlin_for_japanese() {
        let doc = new_doc();
        // "あいうえお" = 5 UTF-16 units (15 UTF-8 bytes).
        core_insert(&doc, "content", 0, "あいうえお");
        core_insert(&doc, "content", 5, "X");
        assert_eq!(core_get_text(&doc, "content"), "あいうえおX");
        core_delete(&doc, "content", 0, 5);
        assert_eq!(core_get_text(&doc, "content"), "X");
    }

    #[test]
    fn utf16_surrogate_pair_counts_two_units() {
        let doc = new_doc();
        // Emoji is a surrogate pair: 2 UTF-16 units in Kotlin.
        core_insert(&doc, "content", 0, "A\u{1F600}B");
        core_insert(&doc, "content", 3, "X");
        assert_eq!(core_get_text(&doc, "content"), "A\u{1F600}XB");
        core_delete(&doc, "content", 1, 2);
        assert_eq!(core_get_text(&doc, "content"), "AXB");
    }
}
