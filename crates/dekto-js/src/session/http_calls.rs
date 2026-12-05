//! The private request primitive app `fetch` is built on: `send(parts)` admits and decodes
//! a request on the JS thread and submits it to the session's [`HttpHost`] without
//! waiting, `cancel(token)` forgets one, and each completion settles its Promise in a
//! later native turn.
//!
//! Neither function is on `__dekto` or `globalThis`: [`functions`] builds them for the
//! prelude, which receives them as arguments. Native trusts nothing the prelude passes:
//! every check here holds against a hostile bundle calling them directly.
//!
//! `send({url, method, headers, body, redirect})` returns `[token, promise]` or throws.
//! The object's own keys must be exactly those five, symbols and non-enumerable keys
//! included, and it must not be a proxy. Each member is read once, in that order, with
//! `[[Get]]`, so a getter runs once, while the request is still being decoded: a `send`
//! from it is refused `reentrant`. `url`, `method` and `redirect` are strings; `headers`
//! is a genuine array of name and value strings, alternating; `body` is `null`, a
//! `Uint8Array` or an `ArrayBuffer`. Every length is checked before the value is copied.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use dekto_core::HostApiError;
use dekto_core::http::{
    Header, HeaderList, HeaderName, HeaderValue, HttpError, HttpRequest, HttpResponse, HttpUrl,
    MAX_IN_FLIGHT, MAX_METHOD_BYTES, MAX_REQUEST_BODY_BYTES, MAX_REQUEST_BYTES_IN_FLIGHT,
    MAX_REQUEST_HEADER_BYTES, MAX_REQUEST_HEADERS, MAX_URL_BYTES, Method, RedirectMode,
    RequestBody,
};
use rquickjs::{Atom, Ctx, Filter, Function, Object, Persistent, Value};

use super::{Ordering, Phase, PromiseResolvers, ServiceKeys, Session, out_of_memory};
use crate::http::{Completion, HttpBusy, HttpHost, HttpLane, HttpReply, HttpTicket, HttpToken};
use crate::properties::define_own;
use crate::web::bytes::{BytesError, copy_bytes};

/// The longest `redirect` value, `"follow"` and `"manual"`.
const MAX_REDIRECT_MODE_BYTES: usize = 6;

/// What the request primitive is installed with, captured before the bundle runs so a
/// bundle that later replaces a global or patches a prototype cannot change them.
pub(crate) struct HttpKeys {
    service: ServiceKeys,
    /// What request bodies are copied with.
    bytes: crate::web::Keys,
    /// The `%TypedArray%.prototype.byteLength` getter as a plain function: a `Uint8Array`'s
    /// current length, which tells a body over its own limit from one over the session's.
    view_length: Persistent<Function<'static>>,
    url: Persistent<Atom<'static>>,
    method: Persistent<Atom<'static>>,
    headers: Persistent<Atom<'static>>,
    body: Persistent<Atom<'static>>,
    redirect: Persistent<Atom<'static>>,
}

impl HttpKeys {
    fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        let atom = |name: &str| -> rquickjs::Result<Persistent<Atom<'static>>> {
            Ok(Persistent::save(ctx, Atom::from_str(ctx.clone(), name)?))
        };
        let view_length = ctx.eval::<Function, _>(
            "Function.prototype.call.bind(Object.getOwnPropertyDescriptor(
                 Object.getPrototypeOf(Uint8Array.prototype), 'byteLength').get)",
        )?;
        Ok(Self {
            service: ServiceKeys::new(ctx)?,
            bytes: crate::web::Keys::new(ctx)?,
            view_length: Persistent::save(ctx, view_length),
            url: atom("url")?,
            method: atom("method")?,
            headers: atom("headers")?,
            body: atom("body")?,
            redirect: atom("redirect")?,
        })
    }
}

/// The error JS receives for `error`: an `Error` whose `message` (the error's text, never
/// a URL, a header or a body) and `code` ([`HttpError::code`]) are own enumerable data
/// properties, built as every host service builds its errors. The prelude rejects `fetch`
/// with a `TypeError` carrying both.
fn http_error<'js>(ctx: &Ctx<'js>, error: HttpError) -> rquickjs::Result<Value<'js>> {
    let message = error.to_string();
    let exception = rquickjs::Exception::from_message(ctx.clone(), &message)?;
    define_own(exception.as_object(), "message", message)?;
    define_own(exception.as_object(), "code", error.code())?;
    Ok(exception.into_value())
}

fn throw_http(ctx: &Ctx<'_>, error: HttpError) -> rquickjs::Error {
    match http_error(ctx, error) {
        Ok(value) => ctx.throw(value),
        Err(error) => error,
    }
}

/// The request primitive for the prelude, and the keys its closures hold weakly: the
/// caller keeps `keys` alive for the session, as the host keeps its service keys, so no
/// reference cycle runs through the engine.
pub(crate) struct HttpFunctions<'js> {
    /// `send(parts) -> [token, promise]`.
    pub(crate) send: Function<'js>,
    /// `cancel(token) -> boolean`: true when the request was in flight and is now
    /// forgotten; its Promise then never settles. Anything else is a no-op.
    pub(crate) cancel: Function<'js>,
    pub(crate) keys: Rc<HttpKeys>,
}

/// Builds the request primitive of `state`'s session, submitting to `http`'s host.
pub(crate) fn functions<'js>(
    ctx: &Ctx<'js>,
    state: &Rc<Session>,
    http: &crate::NativeHttp,
) -> rquickjs::Result<HttpFunctions<'js>> {
    let keys = Rc::new(HttpKeys::new(ctx)?);
    let send_keys = Rc::downgrade(&keys);
    let send_state = Rc::downgrade(state);
    let host = http.host().cloned();
    let send = Function::new(ctx.clone(), move |ctx: Ctx<'js>, parts: Value<'js>| {
        let (keys, state) = upgrade(&send_keys, &send_state)?;
        state.http_send(&ctx, parts, host.as_ref(), &keys)
    })?;
    let cancel_state = Rc::downgrade(state);
    let cancel = Function::new(ctx.clone(), move |token: Value<'js>| {
        cancel_state
            .upgrade()
            .is_some_and(|state| state.http_cancel(&token))
    })?;
    Ok(HttpFunctions { send, cancel, keys })
}

fn upgrade(
    keys: &Weak<HttpKeys>,
    state: &Weak<Session>,
) -> rquickjs::Result<(Rc<HttpKeys>, Rc<Session>)> {
    keys.upgrade()
        .zip(state.upgrade())
        .ok_or(rquickjs::Error::Unknown)
}

/// One request JS waits for.
struct Entry {
    resolvers: PromiseResolvers,
    ticket: Box<dyn HttpTicket>,
    /// Its body's bytes, charged against [`MAX_REQUEST_BYTES_IN_FLIGHT`].
    body_bytes: usize,
}

/// A session's requests in flight: admitted and neither taken by JS nor cancelled. At most
/// [`MAX_IN_FLIGHT`] of them, holding at most [`MAX_REQUEST_BYTES_IN_FLIGHT`] of bodies.
pub(super) struct HttpCalls {
    lane: Arc<HttpLane>,
    entries: RefCell<HashMap<HttpToken, Entry>>,
    /// The sum of the entries' `body_bytes`.
    body_bytes: Cell<usize>,
    next: Cell<Option<HttpToken>>,
}

impl Default for HttpCalls {
    fn default() -> Self {
        Self {
            lane: Arc::default(),
            entries: RefCell::default(),
            body_bytes: Cell::new(0),
            next: Cell::new(Some(HttpToken::FIRST)),
        }
    }
}

impl HttpCalls {
    fn remove(&self, token: HttpToken) -> Option<Entry> {
        let entry = self.entries.borrow_mut().remove(&token)?;
        debug_assert!(self.body_bytes.get() >= entry.body_bytes);
        self.body_bytes
            .set(self.body_bytes.get().saturating_sub(entry.body_bytes));
        Some(entry)
    }

    /// Ends the session's requests: the lane drops every completion, waiting or later, and
    /// each request is cancelled.
    pub(super) fn clear(&self) {
        self.lane.close();
        // Tickets and persistent handles are released outside the borrow.
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        self.body_bytes.set(0);
        for entry in entries.into_values() {
            entry.ticket.cancel();
        }
    }
}

impl Session {
    /// HTTP completions arrive in `lane`.
    pub(crate) fn with_http(mut self, lane: Arc<HttpLane>) -> Self {
        self.http.lane = lane;
        self
    }

    /// Fetch's admission: no acknowledgement is needed, so a session that is waiting for
    /// one takes requests; one that is decoding, stopped or stopping does not.
    fn http_admission(&self) -> Result<(), HttpError> {
        match &*self.phase.borrow() {
            Phase::Decoding | Phase::Acknowledging => Err(HttpError::Reentrant),
            Phase::Stopped { .. } => Err(HttpError::Stopped),
            Phase::Awaiting | Phase::Running if self.interrupt.load(Ordering::Acquire) => {
                Err(HttpError::Stopped)
            }
            Phase::Awaiting | Phase::Running => Ok(()),
        }
    }

    fn http_send<'js>(
        &self,
        ctx: &Ctx<'js>,
        parts: Value<'js>,
        host: Option<&Arc<dyn HttpHost>>,
        keys: &HttpKeys,
    ) -> rquickjs::Result<rquickjs::Array<'js>> {
        let admitted = self.http_admission().and_then(|()| {
            let host = host.ok_or(HttpError::Unavailable)?;
            if self.http.entries.borrow().len() >= MAX_IN_FLIGHT {
                return Err(HttpError::Busy);
            }
            let token = self.http.next.get().ok_or(HttpError::TokenExhausted)?;
            Ok((host, token))
        });
        let (host, token) = admitted.map_err(|error| throw_http(ctx, error))?;
        let awaiting = matches!(*self.phase.borrow(), Phase::Awaiting);
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = decode(parts, keys, &self.http);
        let resume = if awaiting {
            Phase::Awaiting
        } else {
            Phase::Running
        };
        let (request, body_bytes) = match decoded {
            Ok(decoded) => decoded,
            Err(error) => {
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
                    return Err(ctx.throw(pending));
                }
                if !self.stopped() {
                    *self.phase.borrow_mut() = resume;
                }
                return Err(throw_http(ctx, error));
            }
        };
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(throw_http(ctx, HttpError::Stopped));
        }
        *self.phase.borrow_mut() = resume;
        let (promise, resolve, reject) = rquickjs::Promise::new(ctx)?;
        let result = rquickjs::Array::new(ctx.clone())?;
        define_own(result.as_object(), 0, token.number())?;
        define_own(result.as_object(), 1, promise)?;
        // The handle's shutdown closes the lane from another thread before JS stops.
        if !self.http.lane.admit(token) {
            return Err(throw_http(ctx, HttpError::Stopped));
        }
        self.http.next.set(token.next());
        // The host runs no JS, and no borrow is held while it decides.
        let ticket = match host.submit(request, HttpReply::new(self.http.lane.clone(), token)) {
            Ok(ticket) => ticket,
            Err(HttpBusy(reply)) => {
                reply.disarm();
                drop(self.http.lane.forget(token));
                return Err(throw_http(ctx, HttpError::Busy));
            }
        };
        self.http
            .body_bytes
            .set(self.http.body_bytes.get() + body_bytes);
        let previous = self.http.entries.borrow_mut().insert(
            token,
            Entry {
                resolvers: PromiseResolvers {
                    resolve: Persistent::save(ctx, resolve),
                    reject: Persistent::save(ctx, reject),
                },
                ticket,
                body_bytes,
            },
        );
        debug_assert!(previous.is_none(), "tokens are never reused");
        Ok(result)
    }

    /// `cancel(token)`: forgets the request `token` names and cancels it. Its Promise
    /// never settles: the prelude has already rejected the one the app holds.
    fn http_cancel(&self, token: &Value<'_>) -> bool {
        let Some(token) = token.as_number().and_then(HttpToken::from_number) else {
            return false;
        };
        let Some(entry) = self.http.remove(token) else {
            return false;
        };
        // A completion already waiting is dropped here, lease included.
        drop(self.http.lane.forget(token));
        entry.ticket.cancel();
        true
    }

    /// Settles a request with its completion, in a native turn: a response is copied into
    /// the engine heap, then its bytes and lease are released before the Promise settles.
    pub(crate) fn complete_http(
        &self,
        ctx: &Ctx<'_>,
        completion: Completion,
    ) -> rquickjs::Result<()> {
        let Completion {
            token,
            result,
            lease,
        } = completion;
        // Released before settling, so a reaction can send the next request. The lane
        // queues a completion only for an entry: cancelling forgets the token in the
        // lane, and ending the session closes the lane.
        let Some(entry) = self.http.remove(token) else {
            unreachable!("the lane holds completions only for requests in flight");
        };
        let (success, built) = match result {
            Ok(response) => (true, response_value(ctx, &response)),
            Err(error) => (false, http_error(ctx, error)),
        };
        drop(lease);
        self.settle(ctx, entry.resolvers, success, built)
    }
}

/// Decodes `parts` into a request and its body's byte count. A body is refused
/// `too_large` past [`RequestBody::check_len`] and `busy` past what `calls` may still hold
/// under [`MAX_REQUEST_BYTES_IN_FLIGHT`], both before it is copied.
fn decode(
    parts: Value<'_>,
    keys: &HttpKeys,
    calls: &HttpCalls,
) -> Result<(HttpRequest, usize), HttpError> {
    let invalid = || HttpError::InvalidArgument;
    // Checked before any other object operation, so no trap of a proxy runs.
    if parts.is_proxy() || parts.is_array() || parts.is_function() {
        return Err(invalid());
    }
    let object = parts.into_object().ok_or_else(invalid)?;
    let names = [
        &keys.url,
        &keys.method,
        &keys.headers,
        &keys.body,
        &keys.redirect,
    ];
    let mut present = 0_u8;
    for key in object.own_keys::<Atom>(Filter::new().string().symbol()) {
        let key = Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        let position = names
            .iter()
            .position(|name| **name == key)
            .ok_or_else(invalid)?;
        present |= 1 << position;
    }
    if present != 0b1_1111 {
        return Err(invalid());
    }
    let url = string(read(&object, &keys.url)?, MAX_URL_BYTES, keys)?;
    let url = HttpUrl::new(url)?;
    let method = Method::new(&string(
        read(&object, &keys.method)?,
        MAX_METHOD_BYTES,
        keys,
    )?)?;
    let headers = headers(read(&object, &keys.headers)?, keys)?;
    let body = body(&read(&object, &keys.body)?, keys, calls)?;
    let body_bytes = body.as_ref().map_or(0, |body| body.as_bytes().len());
    // A mode name longer than every valid one is not one, however long it is.
    let redirect = string(
        read(&object, &keys.redirect)?,
        MAX_REDIRECT_MODE_BYTES,
        keys,
    )
    .map_err(|_| invalid())
    .and_then(|name| RedirectMode::from_name(&name))?;
    let request = HttpRequest::new(method, url, headers, body, redirect)?;
    Ok((request, body_bytes))
}

fn read<'js>(
    object: &Object<'js>,
    key: &Persistent<Atom<'static>>,
) -> Result<Value<'js>, HttpError> {
    key.clone()
        .restore(object.ctx())
        .and_then(|atom| object.get(atom))
        .map_err(|_| HttpError::InvalidArgument)
}

/// A well-formed string of at most `cap` UTF-16 code units and UTF-8 bytes, refused by
/// its length before it is converted.
fn string(value: Value<'_>, cap: usize, keys: &HttpKeys) -> Result<String, HttpError> {
    super::service_string(value, cap, &keys.service).map_err(|error| match error {
        HostApiError::TooLarge => HttpError::TooLarge,
        _ => HttpError::InvalidArgument,
    })
}

/// A Web IDL `ByteString` of at most `cap` code units: each code unit is at most 0xFF
/// and becomes one byte. The length is checked before the string is converted, which
/// copies at most three bytes per code unit.
fn byte_string(value: Value<'_>, cap: usize, keys: &HttpKeys) -> Result<Vec<u8>, HttpError> {
    let invalid = || HttpError::InvalidArgument;
    let string = value.into_string().ok_or_else(invalid)?;
    let units: u32 = keys
        .service
        .length
        .clone()
        .restore(string.ctx())
        .and_then(|function| function.call((string.clone(),)))
        .map_err(|_| invalid())?;
    if usize::try_from(units).map_or(true, |units| units > cap) {
        return Err(HttpError::TooLarge);
    }
    // A lone surrogate is past 0xFF anyway; refusing it first keeps the conversion exact.
    let valid: bool = keys
        .service
        .well_formed
        .clone()
        .restore(string.ctx())
        .and_then(|function| function.call((string.clone(),)))
        .map_err(|_| invalid())?;
    if !valid {
        return Err(invalid());
    }
    let text = string.to_string().map_err(|_| invalid())?;
    text.chars()
        .map(|character| u8::try_from(u32::from(character)).map_err(|_| invalid()))
        .collect()
}

/// The headers: a genuine array (never a proxy) of names and values, alternating, at
/// most [`MAX_REQUEST_HEADERS`] pairs. Each name and value is held to
/// [`MAX_REQUEST_HEADER_BYTES`] before it is copied, and the list to its caps as it grows.
fn headers(value: Value<'_>, keys: &HttpKeys) -> Result<HeaderList, HttpError> {
    let invalid = || HttpError::InvalidArgument;
    if value.is_proxy() || !value.is_array() {
        return Err(invalid());
    }
    let array = value.into_object().ok_or_else(invalid)?;
    // A genuine array's `length` is an own data property no getter can replace.
    let length: Value = array.get("length").map_err(|_| invalid())?;
    let length = length.as_number().ok_or_else(invalid)?;
    if length > 2.0 * f64::from(u32::try_from(MAX_REQUEST_HEADERS).map_err(|_| invalid())?) {
        return Err(HttpError::TooLarge);
    }
    if !(0.0..=f64::from(u32::MAX)).contains(&length) || length % 2.0 != 0.0 {
        return Err(invalid());
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an even integral number in the u32 range converts exactly"
    )]
    let pairs = (length / 2.0) as u32;
    let mut list = HeaderList::new();
    for pair in 0..pairs {
        // Reading a hole, or an element a getter removed, gives `undefined`: refused.
        let name: Value = array.get(pair * 2).map_err(|_| invalid())?;
        let name = HeaderName::new(&string(name, MAX_REQUEST_HEADER_BYTES, keys)?)?;
        let value: Value = array.get(pair * 2 + 1).map_err(|_| invalid())?;
        let value = HeaderValue::new(&byte_string(value, MAX_REQUEST_HEADER_BYTES, keys)?)?;
        list.push(Header { name, value })?;
    }
    Ok(list)
}

/// The body: `null` for none, or a copy of the bytes of an `ArrayBuffer` or of those a
/// `Uint8Array` views now. A body over [`RequestBody::check_len`] is refused `too_large`,
/// and one over what `calls` may still hold `busy`, both before anything is allocated.
fn body(
    value: &Value<'_>,
    keys: &HttpKeys,
    calls: &HttpCalls,
) -> Result<Option<RequestBody>, HttpError> {
    if value.is_null() {
        return Ok(None);
    }
    let held = MAX_REQUEST_BYTES_IN_FLIGHT.saturating_sub(calls.body_bytes.get());
    let limit = MAX_REQUEST_BODY_BYTES.min(held);
    match copy_bytes(&keys.bytes, value, limit) {
        Ok(bytes) => RequestBody::new(bytes).map(Some),
        Err(BytesError::TooLarge { .. }) if limit < MAX_REQUEST_BODY_BYTES => {
            RequestBody::check_len(length(value, keys)?)?;
            Err(HttpError::Busy)
        }
        Err(BytesError::TooLarge { .. }) => Err(HttpError::TooLarge),
        // After an engine error its exception stays pending, so the caller's heap policy
        // sees it.
        Err(BytesError::NotBytes | BytesError::Engine(_)) => Err(HttpError::InvalidArgument),
    }
}

/// The byte length of `value`, a body [`copy_bytes`] has just found to be a buffer or a
/// `Uint8Array` that is not detached: the captured builtin getter runs no bundle code.
fn length(value: &Value<'_>, keys: &HttpKeys) -> Result<usize, HttpError> {
    let invalid = || HttpError::InvalidArgument;
    let object = value.as_object().ok_or_else(invalid)?;
    if object.as_typed_array::<u8>().is_none() {
        let buffer = rquickjs::ArrayBuffer::from_object(object.clone());
        return probed(object.ctx(), buffer.and_then(|buffer| buffer.as_raw()))?
            .map(std::ptr::NonNull::len)
            .ok_or_else(invalid);
    }
    let length: Value = keys
        .view_length
        .clone()
        .restore(object.ctx())
        .and_then(|function| function.call((value.clone(),)))
        .map_err(|_| invalid())?;
    length
        .as_int()
        .and_then(|length| usize::try_from(length).ok())
        .ok_or_else(invalid)
}

/// What an rquickjs buffer probe found. A probe that finds nothing (a detached buffer)
/// throws a `TypeError` in the engine as it returns `None`; that throw is the probe's own
/// answer and is cleared here, so a decode that goes on leaves no exception pending. An
/// engine failure (memory exhaustion, an interrupt) stays pending and refuses the request,
/// so the caller's heap policy sees it.
fn probed<T>(ctx: &Ctx<'_>, found: Option<T>) -> Result<Option<T>, HttpError> {
    if found.is_some() {
        return Ok(found);
    }
    let pending = ctx.catch();
    if pending.is_uncatchable_error() || out_of_memory(ctx, &pending) {
        drop(ctx.throw(pending));
        return Err(HttpError::InvalidArgument);
    }
    Ok(None)
}

/// A response as the prelude receives it, as own data properties:
/// `{status, url, redirected, headers, body}`. `headers` alternates names and values in
/// the order received, each byte of a value one code unit (an isomorphic decode); `body`
/// is a new `ArrayBuffer` whose bytes are a copy on the engine heap, so the heap limit
/// still bounds what JS keeps.
fn response_value<'js>(ctx: &Ctx<'js>, response: &HttpResponse) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "status", response.status.get())?;
    define_own(&object, "url", response.url.as_str())?;
    define_own(&object, "redirected", response.redirected)?;
    let headers = rquickjs::Array::new(ctx.clone())?;
    // At most `MAX_REQUEST_HEADERS` entries, so every index fits a u32.
    for (index, header) in (0_u32..).step_by(2).zip(&response.headers) {
        define_own(headers.as_object(), index, header.name.as_str())?;
        let value: String = header
            .value
            .as_bytes()
            .iter()
            .map(|&byte| char::from(byte))
            .collect();
        define_own(headers.as_object(), index + 1, value)?;
    }
    define_own(&object, "headers", headers)?;
    let body = rquickjs::ArrayBuffer::new_copy(ctx.clone(), response.body.as_bytes())?;
    define_own(&object, "body", body)?;
    Ok(object.into_value())
}
