//! The private request primitive app `fetch` is built on: `send(parts)` admits and decodes
//! a request on the JS thread and submits it to the session's [`HttpHost`] without
//! waiting, `cancel(token)` forgets one, and the response's head settles its Promise in a
//! later native turn. The head carries `read(all)`, which asks for the body.
//!
//! None of them is on `__dekto` or `globalThis`: [`functions`] builds the first two for the
//! prelude, which receives them as arguments, and a head has no prototype a bundle could
//! patch to see it. Native trusts nothing the prelude passes: every check here holds against
//! a hostile bundle calling them directly.
//!
//! A response JS lets go of before its body ended is cancelled when the engine frees its
//! `read` function, which for a response in no reference cycle is at once.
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
    BodyDemand, BodyPart, HeadBody, Header, HeaderList, HeaderName, HeaderValue, HttpError,
    HttpHead, HttpRequest, HttpUrl, MAX_IN_FLIGHT, MAX_METHOD_BYTES, MAX_REQUEST_BODY_BYTES,
    MAX_REQUEST_BYTES_IN_FLIGHT, MAX_REQUEST_HEADER_BYTES, MAX_REQUEST_HEADERS, MAX_URL_BYTES,
    Method, RedirectMode, RequestBody,
};
use rquickjs::function::Opt;
use rquickjs::{Atom, Ctx, Filter, Function, Object, Persistent, Value};

use super::{Ordering, Phase, PromiseResolvers, ServiceKeys, Session, out_of_memory};
use crate::http::{
    Arrival, AskRefusal, HttpBusy, HttpHost, HttpLane, HttpReply, HttpTicket, HttpToken, Piece,
};
use crate::properties::define_own;
use crate::web::bytes::{BytesError, copy_bytes};

/// The longest `redirect` value, `"follow"` and `"manual"`.
const MAX_REDIRECT_MODE_BYTES: usize = 6;

/// What the request primitive is installed with, captured before the bundle runs so a
/// bundle that later replaces a global or patches a prototype cannot change them.
pub(crate) struct HttpKeys {
    service: ServiceKeys,
    /// What request bodies and socket messages are copied with.
    pub(super) bytes: crate::web::Keys,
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

/// The error JS receives for a request that failed with `error`, in the error's own words.
/// The prelude rejects `fetch` with a `TypeError` made of them.
fn http_error<'js>(ctx: &Ctx<'js>, error: HttpError) -> rquickjs::Result<Value<'js>> {
    coded_error(ctx, error, error.to_string())
}

/// The error JS receives for `error`: an `Error` whose `message` (never a URL, a header or a
/// body) and `code` ([`HttpError::code`]) are own enumerable data properties, built as every
/// host service builds its errors, and so is `cause` ([`node_code`]) when there is one.
pub(super) fn coded_error<'js>(
    ctx: &Ctx<'js>,
    error: HttpError,
    message: String,
) -> rquickjs::Result<Value<'js>> {
    let exception = rquickjs::Exception::from_message(ctx.clone(), &message)?;
    define_own(exception.as_object(), "message", message)?;
    define_own(exception.as_object(), "code", error.code())?;
    if let Some(cause) = node_code(error) {
        define_own(exception.as_object(), "cause", cause)?;
    }
    Ok(exception.into_value())
}

/// Node's name for a failure that sending the request again can mend. Libraries made for
/// Node look for these on an error and on its `cause`, and retry. The names are the nearest
/// ones: one of our errors covers several of Node's (docs/host.md).
const fn node_code(error: HttpError) -> Option<&'static str> {
    match error {
        HttpError::Connect => Some("ECONNREFUSED"),
        HttpError::Broken | HttpError::Protocol => Some("ECONNRESET"),
        HttpError::Timeout => Some("ETIMEDOUT"),
        HttpError::Tls
        | HttpError::Certificate
        | HttpError::Redirect
        | HttpError::TooLarge
        | HttpError::Denied
        | HttpError::Busy
        | HttpError::Stopped
        | HttpError::Reentrant
        | HttpError::TokenExhausted
        | HttpError::Unavailable
        | HttpError::InvalidArgument
        | HttpError::Crashed => None,
    }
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
    /// `send(parts) -> [token, promise]`, a promise of the response's head.
    pub(crate) send: Function<'js>,
    /// `cancel(token) -> boolean`: true when the request was in flight, its body included,
    /// and is now forgotten; none of its promises then settles. Anything else is a no-op.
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

/// One request JS waits for, from its admission until the last of its response is taken.
struct Entry {
    /// The promise the next arrival settles: `send`'s, then the head's `whole`, then that of
    /// each `read`. `None` between an answer and the next `read`.
    waits: Option<PromiseResolvers>,
    /// Its request body's bytes, charged against [`MAX_REQUEST_BYTES_IN_FLIGHT`] until the
    /// head comes, when the client has sent them.
    body_bytes: usize,
    exchange: Rc<Exchange>,
}

/// What a request's entry and its response's `read` function share. It holds no engine
/// handle, so it can be dropped from inside a collection.
struct Exchange {
    token: HttpToken,
    ticket: Box<dyn HttpTicket>,
    standing: Cell<Standing>,
}

/// Whether JS still waits for a request, for those that can outlive its entry.
#[derive(Clone, Copy)]
enum Standing {
    /// It has an entry, or [`HttpCalls::released`] names it.
    Open,
    /// JS has its ending, or let go of it.
    Over,
    /// It ended with this while JS waited for nothing, and the next `read` says so.
    Failed(HttpError),
}

impl Exchange {
    /// Cancels the request if JS still waits for it, and says whether it did.
    fn give_up(&self) -> bool {
        let open = matches!(self.standing.get(), Standing::Open);
        if open {
            self.standing.set(Standing::Over);
            self.ticket.cancel();
        }
        open
    }
}

/// Owned by a response's `read` function: without it nothing can ask for the body any more.
/// Its drop can run inside a collection, so it must not touch the engine, and an entry holds
/// engine handles. So it cancels the request and leaves the entry to
/// [`HttpCalls::reclaim`].
struct ReadGuard {
    exchange: Rc<Exchange>,
    released: Rc<RefCell<Vec<HttpToken>>>,
}

impl Drop for ReadGuard {
    fn drop(&mut self) {
        if self.exchange.give_up() {
            self.released.borrow_mut().push(self.exchange.token);
        }
    }
}

/// A session's requests in flight: admitted and neither ended for JS nor given up by it. At
/// most [`MAX_IN_FLIGHT`] of them, unfinished bodies included, holding at most
/// [`MAX_REQUEST_BYTES_IN_FLIGHT`] of request bodies.
pub(super) struct HttpCalls {
    lane: Arc<HttpLane>,
    entries: RefCell<HashMap<HttpToken, Entry>>,
    /// The requests whose response JS let go of and whose entry is still there, each once.
    /// Borrowed only to push or pop one token, never while the engine runs.
    released: Rc<RefCell<Vec<HttpToken>>>,
    /// The sum of the entries' `body_bytes`.
    body_bytes: Cell<usize>,
    next: Cell<Option<HttpToken>>,
}

impl Default for HttpCalls {
    fn default() -> Self {
        Self {
            lane: Arc::default(),
            entries: RefCell::default(),
            released: Rc::default(),
            body_bytes: Cell::new(0),
            next: Cell::new(Some(HttpToken::FIRST)),
        }
    }
}

impl HttpCalls {
    /// Removes the entry of `token`, which the lane just delivered an arrival for.
    fn ended(&self, token: HttpToken) -> Entry {
        let Some(entry) = self.remove(token) else {
            unreachable!("the lane holds arrivals only for requests in flight")
        };
        entry
    }

    fn remove(&self, token: HttpToken) -> Option<Entry> {
        let entry = self.entries.borrow_mut().remove(&token)?;
        self.discharge(entry.body_bytes);
        Some(entry)
    }

    /// Gives `bytes` of request bodies back.
    fn discharge(&self, bytes: usize) {
        debug_assert!(self.body_bytes.get() >= bytes);
        self.body_bytes
            .set(self.body_bytes.get().saturating_sub(bytes));
    }

    /// Makes the next arrival for `token` settle `waits`, and hands back what it would have
    /// settled, for the caller to settle or drop outside the borrow.
    fn wait(&self, token: HttpToken, waits: Option<PromiseResolvers>) -> Option<PromiseResolvers> {
        let mut entries = self.entries.borrow_mut();
        let Some(entry) = entries.get_mut(&token) else {
            unreachable!("a request JS still waits for has an entry")
        };
        std::mem::replace(&mut entry.waits, waits)
    }

    /// Removes the entries of the responses JS let go of, and what waits for them in the
    /// lane. What is freed here can free other responses, so it goes on until none is left:
    /// an arrival taken right after belongs to an entry.
    fn reclaim(&self) {
        loop {
            let released = self.released.borrow_mut().pop();
            let Some(token) = released else {
                return;
            };
            drop(self.remove(token));
            drop(self.lane.forget(token));
        }
    }

    /// Ends the session's requests: the lane drops every arrival, waiting or later, and each
    /// request is cancelled.
    pub(super) fn clear(&self) {
        self.lane.close();
        // Tickets and persistent handles are released outside the borrow.
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        self.body_bytes.set(0);
        for entry in entries.into_values() {
            entry.exchange.give_up();
        }
    }
}

impl Session {
    /// HTTP responses arrive in `lane`.
    pub(crate) fn with_http(mut self, lane: Arc<HttpLane>) -> Self {
        self.http.lane = lane;
        self
    }

    /// The admission of a request or a socket: no acknowledgement is needed, so a session that
    /// is waiting for one takes them; one that is decoding, stopped or stopping does not.
    pub(super) fn http_admission(&self) -> Result<(), HttpError> {
        match &*self.phase.borrow() {
            Phase::Decoding | Phase::Acknowledging => Err(HttpError::Reentrant),
            Phase::Stopped { .. } => Err(HttpError::Stopped),
            Phase::Awaiting | Phase::Running if self.interrupt.load(Ordering::Acquire) => {
                Err(HttpError::Stopped)
            }
            Phase::Awaiting | Phase::Running => Ok(()),
        }
    }

    /// Runs `decode` on what the prelude passed, which may run bundle code: a call from that
    /// is refused `reentrant`.
    ///
    /// # Errors
    /// Throws, with `throw`, `decode`'s error unless the engine failed
    /// ([`recoverable`](Self::recoverable)), and `stopped` if the session ended meanwhile.
    pub(super) fn decoding<T>(
        &self,
        ctx: &Ctx<'_>,
        throw: fn(&Ctx<'_>, HttpError) -> rquickjs::Error,
        decode: impl FnOnce() -> Result<T, HttpError>,
    ) -> rquickjs::Result<T> {
        let awaiting = matches!(*self.phase.borrow(), Phase::Awaiting);
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = decode();
        let resume = if awaiting {
            Phase::Awaiting
        } else {
            Phase::Running
        };
        let decoded = match decoded {
            Ok(decoded) => decoded,
            Err(error) => {
                let error = self.recoverable(ctx, error)?;
                if !self.stopped() {
                    *self.phase.borrow_mut() = resume;
                }
                return Err(throw(ctx, error));
            }
        };
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(throw(ctx, HttpError::Stopped));
        }
        *self.phase.borrow_mut() = resume;
        Ok(decoded)
    }

    /// Clears what reading an argument refused with `error` left pending, such as a getter's
    /// own exception, and gives `error` back to throw instead.
    ///
    /// # Errors
    /// The engine's own failure keeps unwinding: an interrupt, or memory exhaustion, which
    /// stops the session.
    pub(super) fn recoverable(
        &self,
        ctx: &Ctx<'_>,
        error: HttpError,
    ) -> rquickjs::Result<HttpError> {
        let pending = ctx.catch();
        if pending.is_uncatchable_error() || (out_of_memory(ctx, &pending) && self.exhaust()) {
            return Err(ctx.throw(pending));
        }
        Ok(error)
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
            self.http.reclaim();
            if self.http.entries.borrow().len() >= MAX_IN_FLIGHT {
                return Err(HttpError::Busy);
            }
            let token = self.http.next.get().ok_or(HttpError::TokenExhausted)?;
            Ok((host, token))
        });
        let (host, token) = admitted.map_err(|error| throw_http(ctx, error))?;
        let (request, body_bytes) =
            self.decoding(ctx, throw_http, || decode(parts, keys, &self.http))?;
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
                waits: Some(saved(ctx, resolve, reject)),
                body_bytes,
                exchange: Rc::new(Exchange {
                    token,
                    ticket,
                    standing: Cell::new(Standing::Open),
                }),
            },
        );
        debug_assert!(previous.is_none(), "tokens are never reused");
        Ok(result)
    }

    /// `cancel(token)`: forgets the request `token` names and cancels it. Its promise never
    /// settles: the prelude has already rejected the one the app holds.
    fn http_cancel(&self, token: &Value<'_>) -> bool {
        let Some(token) = token.as_number().and_then(HttpToken::from_number) else {
            return false;
        };
        let Some(entry) = self.http.remove(token) else {
            return false;
        };
        // What already waits is dropped here, lease included.
        drop(self.http.lane.forget(token));
        entry.exchange.give_up();
        true
    }

    /// `read(all)` of the response `guard` belongs to: asks for its body's next bytes, or with
    /// `true` for everything not yet delivered, and returns a promise of `{bytes, end}`: a new
    /// `ArrayBuffer`, and whether the body ends with it. The promise rejects when the body
    /// fails first, and never settles once the request is cancelled. That includes the caller
    /// letting go of `read` itself, so it has to hold that for as long as it waits.
    ///
    /// It throws, and asks nothing, with the code `invalid_argument` for anything but a
    /// boolean, while an earlier promise is pending, for everything once the next bytes were
    /// asked for, and after the body's end; with the body's own failure when that came while
    /// nothing was asked; and as `send` does for a session that takes no calls.
    fn http_read<'js>(
        &self,
        ctx: &Ctx<'js>,
        all: Option<&Value<'js>>,
        guard: &ReadGuard,
    ) -> rquickjs::Result<rquickjs::Promise<'js>> {
        let exchange = &guard.exchange;
        let admitted = self.http_admission().and_then(|()| {
            match exchange.standing.get() {
                Standing::Open => {}
                Standing::Over => return Err(HttpError::InvalidArgument),
                Standing::Failed(error) => return Err(error),
            }
            match all.and_then(Value::as_bool) {
                Some(true) => Ok(BodyDemand::Rest),
                Some(false) => Ok(BodyDemand::Next),
                None => Err(HttpError::InvalidArgument),
            }
        });
        let demand = admitted.map_err(|error| throw_http(ctx, error))?;
        // Made first: once the lane expects an answer, nothing here may fail.
        let (promise, resolve, reject) = rquickjs::Promise::new(ctx)?;
        self.http
            .lane
            .ask(exchange.token, demand)
            .map_err(|refusal| {
                let error = match refusal {
                    // The handle's shutdown closes the lane from another thread.
                    AskRefusal::Forgotten => HttpError::Stopped,
                    AskRefusal::NoHead | AskRefusal::Waiting | AskRefusal::Streaming => {
                        HttpError::InvalidArgument
                    }
                };
                throw_http(ctx, error)
            })?;
        let replaced = self
            .http
            .wait(exchange.token, Some(saved(ctx, resolve, reject)));
        // The head's `whole`, which now never settles, or nothing.
        drop(replaced);
        // No borrow is held: the answer can come from inside this call.
        exchange.ticket.read(demand);
        Ok(promise)
    }

    /// Delivers the oldest arrival of the session's lane, in a native turn, if one is left
    /// once the responses JS let go of are removed.
    pub(crate) fn deliver_http(self: &Rc<Self>, ctx: &Ctx<'_>) -> rquickjs::Result<()> {
        self.http.reclaim();
        let Some(Arrival { token, piece }) = self.http.lane.take() else {
            return Ok(());
        };
        match piece {
            Piece::Head(head) => self.take_head(ctx, token, &head),
            Piece::Part { part, lease } => self.take_part(ctx, token, part, lease),
            Piece::Failure(error) => self.take_failure(ctx, token, error),
        }
    }

    /// Settles `send`'s promise with the response's head.
    fn take_head(
        self: &Rc<Self>,
        ctx: &Ctx<'_>,
        token: HttpToken,
        head: &HttpHead,
    ) -> rquickjs::Result<()> {
        let exchange = {
            let mut entries = self.http.entries.borrow_mut();
            let Some(entry) = entries.get_mut(&token) else {
                unreachable!("the lane holds arrivals only for requests in flight")
            };
            self.http.discharge(std::mem::take(&mut entry.body_bytes));
            entry.exchange.clone()
        };
        // From here the request ends with the guard, also when building the head fails.
        let guard = ReadGuard {
            exchange,
            released: self.http.released.clone(),
        };
        let (built, whole) = match self.head_value(ctx, head, guard) {
            Ok((value, whole)) => (Ok(value), Some(whole)),
            Err(error) => (Err(error), None),
        };
        let Some(resolvers) = self.http.wait(token, whole) else {
            unreachable!("`send`'s promise waits for the head")
        };
        self.settle(ctx, resolvers, true, built)
    }

    /// Settles the waiting promise with a part of the body: its bytes are copied into the
    /// engine heap, then they and their lease are released before the promise settles, so a
    /// reaction can send the next request.
    fn take_part(
        &self,
        ctx: &Ctx<'_>,
        token: HttpToken,
        part: BodyPart,
        lease: Box<dyn Send>,
    ) -> rquickjs::Result<()> {
        let waits = if part.end {
            let entry = self.http.ended(token);
            entry.exchange.standing.set(Standing::Over);
            entry.waits
        } else {
            self.http.wait(token, None)
        };
        let Some(resolvers) = waits else {
            unreachable!("the lane takes a part only as an answer or as an unasked whole body")
        };
        let built = part_value(ctx, &part);
        drop(part);
        drop(lease);
        self.settle(ctx, resolvers, true, built)
    }

    /// Rejects the waiting promise, or keeps the failure for the next `read`.
    fn take_failure(
        &self,
        ctx: &Ctx<'_>,
        token: HttpToken,
        error: HttpError,
    ) -> rquickjs::Result<()> {
        let entry = self.http.ended(token);
        let Some(resolvers) = entry.waits else {
            entry.exchange.standing.set(Standing::Failed(error));
            return Ok(());
        };
        entry.exchange.standing.set(Standing::Over);
        self.settle(ctx, resolvers, false, http_error(ctx, error))
    }

    /// A response's head as the prelude receives it, as own data properties of an object
    /// without a prototype: `{status, url, redirected, headers, body, read, whole}`. `headers`
    /// alternates names and values in the order received, each byte of a value one code unit
    /// (an isomorphic decode). `body` is false when none follows the head. `read` is
    /// [`http_read`](Self::http_read), and `whole` a promise of the same, for a body that ends
    /// before `read` was called; after such a call it never settles. Also returns `whole`'s
    /// resolvers.
    fn head_value<'js>(
        self: &Rc<Self>,
        ctx: &Ctx<'js>,
        head: &HttpHead,
        guard: ReadGuard,
    ) -> rquickjs::Result<(Value<'js>, PromiseResolvers)> {
        let state = Rc::downgrade(self);
        let read = Function::new(ctx.clone(), move |ctx: Ctx<'js>, all: Opt<Value<'js>>| {
            let state = state.upgrade().ok_or(rquickjs::Error::Unknown)?;
            state.http_read(&ctx, all.0.as_ref(), &guard)
        })?;
        let (whole, resolve, reject) = rquickjs::Promise::new(ctx)?;
        let object = bare_object(ctx)?;
        define_own(&object, "status", head.status.get())?;
        define_own(&object, "url", head.url.as_str())?;
        define_own(&object, "redirected", head.redirected)?;
        define_own(&object, "headers", header_values(ctx, &head.headers)?)?;
        define_own(&object, "body", head.body == HeadBody::Follows)?;
        define_own(&object, "read", read)?;
        define_own(&object, "whole", whole)?;
        Ok((object.into_value(), saved(ctx, resolve, reject)))
    }
}

/// A promise's functions, kept outside the engine.
fn saved<'js>(ctx: &Ctx<'js>, resolve: Function<'js>, reject: Function<'js>) -> PromiseResolvers {
    PromiseResolvers {
        resolve: Persistent::save(ctx, resolve),
        reject: Persistent::save(ctx, reject),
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
pub(super) fn string(value: Value<'_>, cap: usize, keys: &HttpKeys) -> Result<String, HttpError> {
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
pub(super) fn headers(value: Value<'_>, keys: &HttpKeys) -> Result<HeaderList, HttpError> {
    let (array, length) = list(value, 2 * MAX_REQUEST_HEADERS)?;
    if length % 2 != 0 {
        return Err(HttpError::InvalidArgument);
    }
    let mut headers = HeaderList::new();
    for index in (0..length).step_by(2) {
        let name = string(element(&array, index)?, MAX_REQUEST_HEADER_BYTES, keys)?;
        let name = HeaderName::new(&name)?;
        let value = byte_string(element(&array, index + 1)?, MAX_REQUEST_HEADER_BYTES, keys)?;
        let value = HeaderValue::new(&value)?;
        headers.push(Header { name, value })?;
    }
    Ok(headers)
}

/// A genuine array, never a proxy, and its length: at most `limit`, else `too_large`.
pub(super) fn list(value: Value<'_>, limit: usize) -> Result<(Object<'_>, u32), HttpError> {
    let invalid = || HttpError::InvalidArgument;
    if value.is_proxy() || !value.is_array() {
        return Err(invalid());
    }
    let array = value.into_object().ok_or_else(invalid)?;
    // A genuine array's `length` is an own data property no getter can replace.
    let length: f64 = array.get("length").map_err(|_| invalid())?;
    if length > f64::from(u32::try_from(limit).map_err(|_| invalid())?) {
        return Err(HttpError::TooLarge);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an array's length is integral, and here at most `limit`, which is a u32"
    )]
    Ok((array, length as u32))
}

/// Reads an element of a [`list`] once, with `[[Get]]`. A hole, or an element a getter removed,
/// gives `undefined`.
pub(super) fn element<'js>(array: &Object<'js>, index: u32) -> Result<Value<'js>, HttpError> {
    array.get(index).map_err(|_| HttpError::InvalidArgument)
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

/// An object without a prototype. A promise that is resolved with an object reads its `then`,
/// which a bundle can define on `Object.prototype`: it must not be handed what native gives
/// the prelude.
pub(super) fn bare_object<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set_prototype(None)?;
    Ok(object)
}

/// `headers` as an array that alternates names and values.
fn header_values<'js>(
    ctx: &Ctx<'js>,
    headers: &HeaderList,
) -> rquickjs::Result<rquickjs::Array<'js>> {
    let array = rquickjs::Array::new(ctx.clone())?;
    // At most `MAX_REQUEST_HEADERS` entries, so every index fits a u32.
    for (index, header) in (0_u32..).step_by(2).zip(headers) {
        define_own(array.as_object(), index, header.name.as_str())?;
        let value: String = header
            .value
            .as_bytes()
            .iter()
            .map(|&byte| char::from(byte))
            .collect();
        define_own(array.as_object(), index + 1, value)?;
    }
    Ok(array)
}

/// A part of a body as the prelude receives it: `{bytes, end}`, as own data properties of an
/// object without a prototype. `bytes` is a new `ArrayBuffer` whose bytes are a copy on the
/// engine heap, so the heap limit still bounds what JS keeps.
fn part_value<'js>(ctx: &Ctx<'js>, part: &BodyPart) -> rquickjs::Result<Value<'js>> {
    let object = bare_object(ctx)?;
    let bytes = rquickjs::ArrayBuffer::new_copy(ctx.clone(), &part.bytes)?;
    define_own(&object, "bytes", bytes)?;
    define_own(&object, "end", part.end)?;
    Ok(object.into_value())
}

#[cfg(test)]
mod tests;
