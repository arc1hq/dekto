//! Native helpers behind the web globals: WHATWG URL parsing and setters, form-urlencoding
//! for `URLSearchParams`, UTF-8 encoding and decoding for `TextEncoder` and `TextDecoder`,
//! and the operating system's random bytes for `crypto` ([`random`]).
//!
//! The prelude that defines those globals receives the helpers from [`install`] as a
//! closure argument, so they are never on `globalThis` or `__dekto`. They still trust
//! nothing they receive: every string is measured by its UTF-16 length before it is
//! converted, every byte view by its length before it is read, and a result that would
//! exceed its limit is refused before it is built. Malformed input throws a `TypeError`;
//! input or output over a limit throws a `RangeError`. An engine error, such as running out
//! of heap, propagates unchanged.

pub(crate) mod bytes;
mod form;
pub(crate) mod load;
pub(crate) mod random;
pub(crate) mod text;
mod url;

use bytes::{BytesError, decode_utf8};
use text::{Decode, Malformed};

use crate::properties::define_own;
use rquickjs::{Ctx, Exception, Function, Object, Persistent, Value, function::Opt};
use std::rc::{Rc, Weak};

/// The longest URL, in UTF-8 bytes, that the URL helpers take or produce: an input, a base,
/// a setter's value and every serialised `href`. It is fetch's request URL limit, so every
/// `href` a helper returns is one `fetch` accepts.
pub(crate) use dekto_core::http::MAX_URL_BYTES;

/// The most UTF-8 bytes a text or form helper takes or produces: a string to encode, bytes
/// to decode, a form string to parse and a serialised form. 16 MiB, the largest request or
/// response body fetch carries, so every body converts.
pub(crate) const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// Why a helper refused its input.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WebError {
    /// An input, or the result it would produce, is over its limit in UTF-8 bytes.
    #[error("input is over the limit of {limit} bytes")]
    TooLarge {
        /// The limit that was exceeded.
        limit: usize,
    },
    /// An argument that must be a string is not one.
    #[error("expected a string")]
    NotAString,
    /// An argument that must be a boolean is not one.
    #[error("expected a boolean")]
    NotABoolean,
    /// An argument that must be a whole number from 0 is not one.
    #[error("expected a whole number from 0")]
    NotALength,
    /// The URL or its base does not parse, or an `href` setter's value does not.
    #[error("Invalid URL")]
    InvalidUrl,
    /// A URL setter name other than the ten the URL standard defines.
    #[error("unknown URL component")]
    UnknownComponent,
    /// The form serialiser's argument is not an array of `[name, value]` string pairs.
    #[error("expected an array of [name, value] string pairs")]
    NotPairs,
    /// The bytes are not an `ArrayBuffer` or `Uint8Array`, or their buffer is detached or
    /// out of bounds.
    #[error("expected an ArrayBuffer or Uint8Array that is not detached")]
    NotBytes,
    /// Fatal decoding met bytes that are not UTF-8.
    #[error("The encoded data was not valid utf-8")]
    Malformed,
    /// The session that installed the helpers has ended.
    #[error("the web helpers are closed")]
    Closed,
    /// The engine failed, for example out of heap; its exception is still pending.
    #[error(transparent)]
    Engine(#[from] rquickjs::Error),
}

impl WebError {
    /// Turns the refusal into the exception JS sees. An engine error keeps its own pending
    /// exception, so an out-of-memory or interrupt is never turned into a catchable error.
    fn throw(self, ctx: &Ctx<'_>) -> rquickjs::Error {
        match self {
            Self::Engine(error) => error,
            Self::TooLarge { .. } => Exception::throw_range(ctx, &self.to_string()),
            _ => Exception::throw_type(ctx, &self.to_string()),
        }
    }
}

impl From<Malformed> for WebError {
    fn from(_: Malformed) -> Self {
        Self::Malformed
    }
}

impl From<BytesError> for WebError {
    fn from(error: BytesError) -> Self {
        match error {
            BytesError::NotBytes => Self::NotBytes,
            BytesError::TooLarge { limit } => Self::TooLarge { limit },
            BytesError::Engine(error) => Self::Engine(error),
        }
    }
}

/// The intrinsics the helpers call, captured before any bundle code runs so that a bundle
/// that patches a prototype cannot reach them. Each is a builtin that runs no bundle code.
///
/// Native closures must hold these through a `Weak`, and the owner must drop them before
/// the runtime: a closure that held them strongly would close an engine reference cycle
/// the collector cannot see.
pub(crate) struct Keys {
    /// `(value) => value.length`: a string primitive's own length, which no bundle can
    /// redefine, read without copying the string.
    length: Persistent<Function<'static>>,
    /// `String.prototype.toWellFormed` as a plain function: lone surrogates become U+FFFD,
    /// which is how the URL, form and encoding standards convert a JS string.
    to_well_formed: Persistent<Function<'static>>,
    /// The `%TypedArray%.prototype.byteOffset` getter as a plain function.
    view_offset: Persistent<Function<'static>>,
    /// The `%TypedArray%.prototype.byteLength` getter as a plain function: a view's current
    /// length, which follows a resizable buffer, and 0 when it is detached or out of bounds.
    view_length: Persistent<Function<'static>>,
}

impl Keys {
    /// Captures the intrinsics from `ctx`'s current globals. Call it before any bundle code
    /// runs.
    pub(crate) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        let getter = |name: &str| -> rquickjs::Result<Persistent<Function<'static>>> {
            let source = format!(
                "Function.prototype.call.bind(Object.getOwnPropertyDescriptor(
                     Object.getPrototypeOf(Uint8Array.prototype), '{name}').get)"
            );
            Ok(Persistent::save(ctx, ctx.eval::<Function, _>(source)?))
        };
        Ok(Self {
            length: Persistent::save(ctx, ctx.eval::<Function, _>("(value) => value.length")?),
            to_well_formed: Persistent::save(
                ctx,
                ctx.eval::<Function, _>(
                    "Function.prototype.call.bind(String.prototype.toWellFormed)",
                )?,
            ),
            view_offset: getter("byteOffset")?,
            view_length: getter("byteLength")?,
        })
    }

    /// A JS string as UTF-8, lone surrogates replaced by U+FFFD, refused with
    /// [`WebError::TooLarge`] when it is over `limit` bytes. The UTF-16 length is checked
    /// before any conversion: each code unit needs at least one byte, and converting an
    /// oversized wide string first could exhaust the heap and stop the session instead.
    fn string(&self, value: Value<'_>, limit: usize) -> Result<String, WebError> {
        if !value.is_string() {
            return Err(WebError::NotAString);
        }
        let ctx = value.ctx().clone();
        let units: u32 = self.length.clone().restore(&ctx)?.call((value.clone(),))?;
        if usize::try_from(units).map_or(true, |units| units > limit) {
            return Err(WebError::TooLarge { limit });
        }
        let well_formed: rquickjs::String =
            self.to_well_formed.clone().restore(&ctx)?.call((value,))?;
        // At most three bytes per code unit, so this copy is bounded by three times the limit.
        // When the engine cannot allocate it, `JS_ToCStringLen` leaves its out-of-memory
        // exception pending and rquickjs reports `Unknown`; throwing that would replace the
        // engine's exception with a catchable one, so the pending exception is kept.
        let text = well_formed.to_string().map_err(|error| {
            if ctx.has_exception() {
                rquickjs::Error::Exception
            } else {
                error
            }
        })?;
        if text.len() > limit {
            return Err(WebError::TooLarge { limit });
        }
        Ok(text)
    }
}

/// The helper object for the web prelude and the keys its functions borrow.
pub(crate) struct Helpers<'js> {
    /// `{ parseUrl, setUrl, formParse, formSerialize, utf8Encode, utf8Decode }`, each an own
    /// data property. The prelude captures them before the bundle runs.
    pub(crate) object: Object<'js>,
    /// The functions hold only weak references to these, so that no engine reference cycle
    /// runs through native closures. The session keeps it until it ends and drops it before
    /// the runtime; after that every helper throws a `TypeError`.
    pub(crate) keys: Rc<Keys>,
}

/// Builds the helpers in `ctx`. Call it before any bundle code runs, as `host.js` is.
///
/// - `parseUrl(input, base?)` parses `input` against `base` (a string, or absent or
///   `undefined`) and returns the URL's components (see [`url::components`]).
/// - `setUrl(href, component, value)` applies the URL standard's setter for `component`
///   (`"href"`, `"protocol"`, `"username"`, `"password"`, `"host"`, `"hostname"`,
///   `"port"`, `"pathname"`, `"search"` or `"hash"`) to the URL `href` and returns the new
///   components. A value the standard's setter ignores leaves them unchanged; only `"href"`
///   throws for a value that does not parse.
/// - `formParse(input)` returns the `[name, value]` pairs of an
///   `application/x-www-form-urlencoded` string.
/// - `formSerialize(pairs)` serialises `[name, value]` string pairs back to one.
/// - `utf8Encode(input)` returns a new `Uint8Array` with the string's UTF-8 bytes.
/// - `utf8Decode(bytes, fatal, stripBom)` decodes an `ArrayBuffer` or `Uint8Array`.
/// - `maxBodyBytes` is [`MAX_TEXT_BYTES`], for a response body the prelude collects itself.
pub(crate) fn install<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Helpers<'js>> {
    let keys = Rc::new(Keys::new(ctx)?);
    let object = Object::new(ctx.clone())?;
    let weak = Rc::downgrade(&keys);
    let parse = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, input: Value<'js>, base: Opt<Value<'js>>| {
            let parsed = upgrade(&weak).and_then(|keys| parse_url(&keys, input, base.0));
            thrown(
                &ctx,
                parsed.and_then(|parsed| url::components(&ctx, &parsed)),
            )
        },
    )?;
    define_own(&object, "parseUrl", parse)?;
    let weak = Rc::downgrade(&keys);
    let set = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, href: Value<'js>, component: Value<'js>, value: Value<'js>| {
            let updated = upgrade(&weak).and_then(|keys| set_url(&keys, href, component, value));
            thrown(
                &ctx,
                updated.and_then(|updated| url::components(&ctx, &updated)),
            )
        },
    )?;
    define_own(&object, "setUrl", set)?;
    let weak = Rc::downgrade(&keys);
    let parse = Function::new(ctx.clone(), move |ctx: Ctx<'js>, input: Value<'js>| {
        let input = upgrade(&weak).and_then(|keys| keys.string(input, MAX_TEXT_BYTES));
        thrown(&ctx, input.and_then(|input| form::parse(&ctx, &input)))
    })?;
    define_own(&object, "formParse", parse)?;
    let weak = Rc::downgrade(&keys);
    let serialize = Function::new(ctx.clone(), move |ctx: Ctx<'js>, pairs: Value<'js>| {
        let text = upgrade(&weak).and_then(|keys| form::serialize(&keys, pairs));
        thrown(&ctx, text.and_then(|text| js_string(&ctx, &text)))
    })?;
    define_own(&object, "formSerialize", serialize)?;
    let weak = Rc::downgrade(&keys);
    let encode = Function::new(ctx.clone(), move |ctx: Ctx<'js>, input: Value<'js>| {
        let text = upgrade(&weak).and_then(|keys| keys.string(input, MAX_TEXT_BYTES));
        thrown(&ctx, text.and_then(|text| text::encode(&ctx, &text)))
    })?;
    define_own(&object, "utf8Encode", encode)?;
    let weak = Rc::downgrade(&keys);
    let decode = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, bytes: Value<'js>, fatal: Value<'js>, strip_bom: Value<'js>| {
            let text =
                upgrade(&weak).and_then(|keys| utf8_decode(&keys, &bytes, &fatal, &strip_bom));
            thrown(&ctx, text.and_then(|text| js_string(&ctx, &text)))
        },
    )?;
    define_own(&object, "utf8Decode", decode)?;
    define_own(&object, "maxBodyBytes", MAX_TEXT_BYTES)?;
    Ok(Helpers { object, keys })
}

/// The helper's result, or the exception its refusal throws.
fn thrown<T>(ctx: &Ctx<'_>, result: Result<T, WebError>) -> rquickjs::Result<T> {
    result.map_err(|error| error.throw(ctx))
}

fn upgrade(keys: &Weak<Keys>) -> Result<Rc<Keys>, WebError> {
    keys.upgrade().ok_or(WebError::Closed)
}

fn js_string<'js>(ctx: &Ctx<'js>, text: &str) -> Result<rquickjs::String<'js>, WebError> {
    Ok(rquickjs::String::from_str(ctx.clone(), text)?)
}

fn parse_url(
    keys: &Keys,
    input: Value<'_>,
    base: Option<Value<'_>>,
) -> Result<::url::Url, WebError> {
    let input = keys.string(input, MAX_URL_BYTES)?;
    let base = match base {
        Some(base) if !base.is_undefined() => Some(keys.string(base, MAX_URL_BYTES)?),
        _ => None,
    };
    url::parse(&input, base.as_deref())
}

fn set_url(
    keys: &Keys,
    href: Value<'_>,
    component: Value<'_>,
    value: Value<'_>,
) -> Result<::url::Url, WebError> {
    let href = keys.string(href, MAX_URL_BYTES)?;
    // A component name is a short ASCII word; anything longer names none.
    let component = url::Component::named(&keys.string(component, MAX_URL_BYTES)?)?;
    let value = keys.string(value, MAX_URL_BYTES)?;
    url::set(&href, component, &value)
}

fn utf8_decode(
    keys: &Keys,
    bytes: &Value<'_>,
    fatal: &Value<'_>,
    strip_bom: &Value<'_>,
) -> Result<String, WebError> {
    let mode = Decode {
        fatal: fatal.as_bool().ok_or(WebError::NotABoolean)?,
        strip_bom: strip_bom.as_bool().ok_or(WebError::NotABoolean)?,
    };
    Ok(decode_utf8(keys, bytes, MAX_TEXT_BYTES, mode)??)
}
