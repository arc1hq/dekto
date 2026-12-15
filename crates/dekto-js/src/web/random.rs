//! The random bytes behind `crypto.getRandomValues` and `crypto.randomUUID`.
//!
//! They come from the operating system and nowhere else: when it fails, the call fails.
//! Nothing here writes into memory of the engine's: JS gets a new array of bytes, and the
//! prelude copies it into the app's.

use super::{WebError, thrown};
use rquickjs::{Ctx, Function, TypedArray, Value};

/// The most bytes one call returns: what the Web Cryptography standard lets one
/// `getRandomValues` fill.
pub(crate) const MAX_RANDOM_BYTES: usize = 65_536;

/// Fills a whole buffer with random bytes, or fails. After a failure the buffer's contents
/// mean nothing and must not be used.
pub(crate) type Source = fn(&mut [u8]) -> Result<(), SourceFailed>;

/// The source gave no random bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the source of random bytes failed")]
pub(crate) struct SourceFailed;

/// The operating system's source, the only one outside tests. On macOS it is
/// `getentropy`, which needs no file and does not block once the system has started.
///
/// # Errors
///
/// [`SourceFailed`] when the system call fails.
pub(crate) fn system(bytes: &mut [u8]) -> Result<(), SourceFailed> {
    getrandom::fill(bytes).map_err(|_| SourceFailed)
}

/// `(length) => Uint8Array | undefined`: `length` new bytes from `source`, or `undefined`
/// when it failed, for which the prelude throws an `OperationError`.
///
/// Only the prelude holds the function, but it trusts no length: one that is not a whole
/// number from 0 throws a `TypeError` and one over [`MAX_RANDOM_BYTES`] a `RangeError`, both
/// before anything is allocated.
pub(super) fn function<'js>(ctx: &Ctx<'js>, source: Source) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |ctx: Ctx<'js>, length: Value<'js>| {
        thrown(&ctx, random_bytes(&ctx, &length, source))
    })
}

fn random_bytes<'js>(
    ctx: &Ctx<'js>,
    length: &Value<'js>,
    source: Source,
) -> Result<Option<TypedArray<'js, u8>>, WebError> {
    let length = length
        .as_int()
        .and_then(|length| usize::try_from(length).ok())
        .ok_or(WebError::NotALength)?;
    if length > MAX_RANDOM_BYTES {
        return Err(WebError::TooLarge {
            limit: MAX_RANDOM_BYTES,
        });
    }
    let mut bytes = vec![0; length];
    match source(&mut bytes) {
        Ok(()) => Ok(Some(TypedArray::new_copy(ctx.clone(), bytes)?)),
        Err(SourceFailed) => Ok(None),
    }
}

#[cfg(test)]
mod tests;
