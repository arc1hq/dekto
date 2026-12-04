//! UTF-8 encoding and decoding as the Encoding standard's `TextEncoder` and `TextDecoder`
//! do it for UTF-8.

use super::WebError;
use rquickjs::{Ctx, TypedArray};

/// How [`decode`] treats a byte order mark and bytes that are not UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Decode {
    /// Refuse malformed input instead of replacing it.
    pub(crate) fatal: bool,
    /// Drop one leading UTF-8 byte order mark, as `TextDecoder` does unless `ignoreBOM`.
    pub(crate) strip_bom: bool,
}

/// Fatal decoding met bytes that are not UTF-8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the bytes are not UTF-8")]
pub(crate) struct Malformed;

const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Decodes `bytes` as UTF-8. Without `fatal`, each maximal ill-formed subsequence becomes
/// one U+FFFD, which is the Encoding standard's rule and the one `String::from_utf8_lossy`
/// follows.
///
/// # Errors
///
/// [`Malformed`] when `mode.fatal` is set and `bytes` (after a stripped BOM) is not UTF-8.
pub(crate) fn decode(bytes: &[u8], mode: Decode) -> Result<String, Malformed> {
    let bytes = if mode.strip_bom {
        bytes.strip_prefix(&BOM).unwrap_or(bytes)
    } else {
        bytes
    };
    if mode.fatal {
        return std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| Malformed);
    }
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

/// A new `Uint8Array` over a new `ArrayBuffer` holding `text`'s UTF-8 bytes. The buffer is a
/// copy on the engine heap, so the heap limit bounds what JS keeps.
///
/// # Errors
///
/// [`WebError::Engine`] when the engine cannot allocate it.
pub(super) fn encode<'js>(ctx: &Ctx<'js>, text: &str) -> Result<TypedArray<'js, u8>, WebError> {
    Ok(TypedArray::new_copy(ctx.clone(), text.as_bytes())?)
}
