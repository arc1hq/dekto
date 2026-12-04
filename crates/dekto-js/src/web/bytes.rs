//! Reading the bytes of an `ArrayBuffer` or `Uint8Array` from native code: the copy of a
//! request body, and the decoding behind `TextDecoder` and `Response.text()`.
//!
//! Safe rquickjs reads a view one integer-indexed property get at a time, as module
//! arguments are read. Copying 16 MiB that way took a median 1.05 s in the test build
//! (`QuickJS` at opt-level 2), against a 20 ms budget for a body of the largest size
//! fetch carries. So this module borrows a buffer as one slice, which rquickjs offers only
//! as an unsafe accessor, inside one private function, [`with_bytes`]; the same copy then
//! took 0.47 ms. Its callers here only copy or decode the slice into memory Rust owns.
//!
//! A `Uint8Array`'s range is read from the builtin `byteOffset` and `byteLength` getters,
//! not from the engine's typed-array record: for a view that tracks a resizable buffer,
//! `JS_GetTypedArrayBuffer` and `JS_GetUint8Array` report the length the view had when it
//! was made (quickjs.c:59918-59939, 59943-59966; a resize updates only the element count,
//! 59475-59509), so a grown buffer would be read short.
//!
//! Line numbers below are for the `QuickJS` sources vendored by rquickjs-sys 0.14.0
//! (`quickjs/quickjs.c`) and for rquickjs-core 0.14.0, both pinned by `Cargo.lock`.

use super::Keys;
use super::text::{self, Decode, Malformed};
use crate::diagnostics::out_of_memory;
use rquickjs::{ArrayBuffer, Ctx, Value};
use std::ptr::NonNull;

/// Why bytes could not be read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BytesError {
    /// The value is not an `ArrayBuffer` or `Uint8Array` (a proxy of one included), or its
    /// buffer is detached, or the view is out of its resizable buffer's bounds.
    #[error("expected an ArrayBuffer or Uint8Array that is not detached")]
    NotBytes,
    /// The bytes are more than the caller's limit.
    #[error("over the limit of {limit} bytes")]
    TooLarge {
        /// The caller's limit, in bytes.
        limit: usize,
    },
    /// The engine failed while the value was inspected, for example out of heap or
    /// interrupted; its exception is pending again.
    #[error(transparent)]
    Engine(rquickjs::Error),
}

/// A copy of the bytes of an `ArrayBuffer`, or of the bytes a `Uint8Array` views now,
/// refused before anything is allocated when there are more than `limit`. Runs no bundle
/// code: `keys`' getters are builtins captured before the bundle ran.
///
/// # Errors
///
/// [`BytesError::NotBytes`] for any other value or a detached or out-of-bounds view,
/// [`BytesError::TooLarge`] over `limit`, and [`BytesError::Engine`] when the engine
/// failed while the value was inspected.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "fetch's request bodies are the first caller; until then only tests are"
    )
)]
pub(crate) fn copy_bytes(
    keys: &Keys,
    value: &Value<'_>,
    limit: usize,
) -> Result<Vec<u8>, BytesError> {
    with_bytes(keys, value, limit, <[u8]>::to_vec)
}

/// The bytes of an `ArrayBuffer` or `Uint8Array`, decoded as UTF-8 in `mode` without
/// copying them first. Runs no bundle code.
///
/// # Errors
///
/// As [`copy_bytes`] for the value; the inner [`Malformed`] when `mode.fatal` is set and
/// the bytes are not UTF-8.
pub(crate) fn decode_utf8(
    keys: &Keys,
    value: &Value<'_>,
    limit: usize,
    mode: Decode,
) -> Result<Result<String, Malformed>, BytesError> {
    with_bytes(keys, value, limit, |bytes| text::decode(bytes, mode))
}

/// Lends `read` the bytes `value` holds and returns what it makes of them.
///
/// `read` must only copy or decode the slice with code that cannot reach the engine. The
/// two functions above are its only callers and pass `<[u8]>::to_vec` and
/// [`text::decode`]: plain Rust over a `&[u8]`, given no `Ctx`. Its result cannot borrow
/// the slice, whose lifetime ends with this call.
#[expect(
    unsafe_code,
    reason = "rquickjs lends a buffer as a slice only unsafely; reading per byte is 50x too slow"
)]
fn with_bytes<R>(
    keys: &Keys,
    value: &Value<'_>,
    limit: usize,
    read: impl FnOnce(&[u8]) -> R,
) -> Result<R, BytesError> {
    let View {
        buffer,
        start,
        length,
    } = view(keys, value, limit)?;
    // SAFETY: `buffer` points to `buffer.len()` readable, initialised bytes that nothing
    // writes, moves or frees until this function returns.
    // - It is the live data of an `ArrayBuffer` (or `SharedArrayBuffer`) that is not
    //   detached: `JS_GetArrayBuffer` (quickjs.c:59454-59468) refuses a detached buffer
    //   and returns its `data` and current `byte_length`, which a resize keeps in step.
    // - The bytes are initialised: the engine zeroes a new buffer (`js_mallocz`,
    //   quickjs.c:59122) or copies into it (59146-59147); a buffer adopted from Rust is an
    //   initialised `Vec`. The length is at most `INT32_MAX` (59089-59091), so it fits in
    //   `isize`.
    // - The buffer stays alive: `value` is borrowed for this whole call and holds a
    //   reference to the object, and a typed array holds one to its buffer. The engine's
    //   collector frees only unreferenced objects and never moves memory.
    // - Nothing changes the bytes or frees, detaches or resizes the buffer, because the
    //   engine is not entered again until the slice is gone: `view` made its last engine
    //   call before returning; writes, `transfer`, `resize` and detaching all need JS or an
    //   engine call; and `read` is plain Rust that is given no `Ctx` (see above). The
    //   engine runs only on this thread (`Ctx` is `!Send`), and dekto-js holds no other
    //   reference into engine memory.
    let bytes = unsafe { buffer.as_ref() };
    // The view's own range is checked here, so a wrong offset or length is refused, never
    // read out of bounds.
    let viewed = start
        .checked_add(length)
        .and_then(|end| bytes.get(start..end))
        .ok_or(BytesError::NotBytes)?;
    Ok(read(viewed))
}

/// A whole buffer and the range of it a value views.
struct View {
    /// The live bytes of the buffer, valid only until the engine is entered again.
    buffer: NonNull<[u8]>,
    start: usize,
    length: usize,
}

/// Finds the buffer and range `value` holds: all of an `ArrayBuffer`, or a `Uint8Array`'s
/// current range of its buffer. Refuses more than `limit` bytes before anything else.
/// Every engine call happens here, before [`with_bytes`] borrows the bytes.
fn view(keys: &Keys, value: &Value<'_>, limit: usize) -> Result<View, BytesError> {
    // Checked before any other object operation, so no trap of a proxy runs.
    if value.is_proxy() {
        return Err(BytesError::NotBytes);
    }
    let ctx = value.ctx();
    let object = value.as_object().ok_or(BytesError::NotBytes)?;
    // Reading the class runs nothing and throws nothing (`JS_GetTypedArrayType`,
    // quickjs.c:62350-62357).
    let Some(array) = object.as_typed_array::<u8>() else {
        let buffer = ArrayBuffer::from_object(object.clone()).and_then(|buffer| buffer.as_raw());
        let buffer = probed(ctx, buffer)?.ok_or(BytesError::NotBytes)?;
        if buffer.len() > limit {
            return Err(BytesError::TooLarge { limit });
        }
        return Ok(View {
            buffer,
            start: 0,
            length: buffer.len(),
        });
    };
    let length = getter(&keys.view_length, value)?;
    if length > limit {
        return Err(BytesError::TooLarge { limit });
    }
    let start = getter(&keys.view_offset, value)?;
    // `JS_GetTypedArrayBuffer` throws for a view out of its buffer's bounds, detached
    // included (quickjs.c:59928-59929).
    let buffer = match array.arraybuffer() {
        Ok(buffer) => buffer,
        Err(rquickjs::Error::Exception) => return Err(refused(ctx)),
        Err(error) => return Err(BytesError::Engine(error)),
    };
    let buffer = probed(ctx, buffer.as_raw())?.ok_or(BytesError::NotBytes)?;
    Ok(View {
        buffer,
        start,
        length,
    })
}

/// Calls one of the captured `%TypedArray%.prototype` getters on a genuine `Uint8Array`.
/// They return an integer from 0 to `INT32_MAX`.
fn getter(
    function: &rquickjs::Persistent<rquickjs::Function<'static>>,
    value: &Value<'_>,
) -> Result<usize, BytesError> {
    let result: Value = function
        .clone()
        .restore(value.ctx())
        .and_then(|function| function.call((value.clone(),)))
        .map_err(BytesError::Engine)?;
    let number = result.as_int().ok_or(BytesError::NotBytes)?;
    usize::try_from(number).map_err(|_| BytesError::NotBytes)
}

/// `found`, or `None` after taking the exception the failed probe left pending: the engine
/// throws a `TypeError` for another class or a detached buffer.
fn probed<T>(ctx: &Ctx<'_>, found: Option<T>) -> Result<Option<T>, BytesError> {
    if found.is_some() {
        return Ok(found);
    }
    match refused(ctx) {
        BytesError::NotBytes => Ok(None),
        error => Err(error),
    }
}

/// Takes the exception a refused probe left pending and reports [`BytesError::NotBytes`],
/// unless it is uncatchable or out of memory: that one is put back and reported as an
/// engine failure, so the session still sees it.
fn refused(ctx: &Ctx<'_>) -> BytesError {
    let pending = ctx.catch();
    if pending.is_uncatchable_error() || out_of_memory(ctx, &pending) {
        return BytesError::Engine(ctx.throw(pending));
    }
    BytesError::NotBytes
}
