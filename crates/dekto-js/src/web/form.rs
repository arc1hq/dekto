//! `application/x-www-form-urlencoded` parsing and serialising for `URLSearchParams`,
//! through the `form_urlencoded` crate the `url` crate re-exports. Its parser is the
//! standard's: `+` is a space, a malformed `%` escape stays as written, and decoded bytes
//! that are not UTF-8 become U+FFFD. Its serialiser keeps ASCII alphanumerics and `*-._`,
//! writes a space as `+` and percent-encodes every other UTF-8 byte.

use super::{Keys, MAX_TEXT_BYTES, WebError};
use crate::properties::define_own;
use ::url::form_urlencoded;
use rquickjs::{Array, Ctx, Value};

/// The `[name, value]` pairs of `input`, in order, as an array of two-element arrays of
/// strings. Empty sequences between `&`s are skipped; a sequence without `=` has an empty
/// value.
///
/// # Errors
///
/// [`WebError::Engine`] when the engine cannot allocate the arrays or strings.
pub(super) fn parse<'js>(ctx: &Ctx<'js>, input: &str) -> Result<Array<'js>, WebError> {
    let pairs = Array::new(ctx.clone())?;
    // Each pair takes at least one byte of an input of at most `MAX_TEXT_BYTES`, so the
    // index stays far below `u32::MAX`.
    for (index, (name, value)) in (0_u32..).zip(form_urlencoded::parse(input.as_bytes())) {
        let pair = Array::new(ctx.clone())?;
        define_own(pair.as_object(), 0_u32, name.as_ref())?;
        define_own(pair.as_object(), 1_u32, value.as_ref())?;
        define_own(pairs.as_object(), index, pair)?;
    }
    Ok(pairs)
}

/// Serialises an array of `[name, value]` string pairs, joined by `&`.
///
/// Elements are read with `[[Get]]`, so an accessor element runs while the pairs are read;
/// nothing native is borrowed then. Lone surrogates in a name or value become U+FFFD.
///
/// # Errors
///
/// [`WebError::NotPairs`] unless `pairs` is an array (not a proxy) whose every element is an
/// array (not a proxy) of exactly two members; [`WebError::NotAString`] when a member is not
/// a string; [`WebError::TooLarge`] as soon as the output would be over [`MAX_TEXT_BYTES`],
/// which also bounds how many elements are read.
pub(super) fn serialize(keys: &Keys, pairs: Value<'_>) -> Result<String, WebError> {
    let pairs = genuine_array(pairs)?;
    let mut output = Output::default();
    // At most `i32::MAX` elements, so every index converts to the engine's `u32` exactly.
    for index in 0..length(&pairs)? {
        let pair = genuine_array(pairs.get(index)?)?;
        if length(&pair)? != 2 {
            return Err(WebError::NotPairs);
        }
        if index > 0 {
            output.push("&")?;
        }
        output.encoded(keys, pair.get(0)?)?;
        output.push("=")?;
        output.encoded(keys, pair.get(1)?)?;
    }
    Ok(output.text)
}

/// A serialised form that never grows past [`MAX_TEXT_BYTES`].
#[derive(Default)]
struct Output {
    text: String,
}

impl Output {
    fn push(&mut self, chunk: &str) -> Result<(), WebError> {
        if self.text.len() + chunk.len() > MAX_TEXT_BYTES {
            return Err(WebError::TooLarge {
                limit: MAX_TEXT_BYTES,
            });
        }
        self.text.push_str(chunk);
        Ok(())
    }

    /// Appends the serialised string `value`. Serialising never shortens a string, so one
    /// longer than the bytes left is refused before it is converted.
    fn encoded(&mut self, keys: &Keys, value: Value<'_>) -> Result<(), WebError> {
        let left = MAX_TEXT_BYTES - self.text.len();
        let text = keys.string(value, left).map_err(|error| match error {
            WebError::TooLarge { .. } => WebError::TooLarge {
                limit: MAX_TEXT_BYTES,
            },
            other => other,
        })?;
        form_urlencoded::byte_serialize(text.as_bytes()).try_for_each(|chunk| self.push(chunk))
    }
}

/// `value` as an array, refused before any other object operation if it is a proxy, so no
/// trap runs.
fn genuine_array(value: Value<'_>) -> Result<Array<'_>, WebError> {
    if value.is_proxy() || !value.is_array() {
        return Err(WebError::NotPairs);
    }
    value.into_array().ok_or(WebError::NotPairs)
}

/// The length of a genuine array, an own data property no getter can replace. `QuickJS`
/// stores a length past `i32::MAX` as a float; at one byte per pair at least, such an array
/// could never serialise within [`MAX_TEXT_BYTES`].
fn length(array: &Array<'_>) -> Result<usize, WebError> {
    let length: Value = array.as_object().get("length")?;
    let length = length.as_int().ok_or(WebError::TooLarge {
        limit: MAX_TEXT_BYTES,
    })?;
    usize::try_from(length).map_err(|_| WebError::NotPairs)
}
