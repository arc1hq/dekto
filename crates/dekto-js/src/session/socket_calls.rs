//! The private functions an app's `WebSocket` is built on: `open(url, protocols, headers,
//! deliver)` opens a socket through the session's [`SocketHost`] without waiting and returns its
//! token, and `send`, `close` and `buffered` take that token. What happens to the socket comes
//! to `deliver`, one call in a native turn of its own.
//!
//! None of them is on `__dekto` or `globalThis`: [`functions`] builds them for the prelude, which
//! receives them as arguments. Native trusts nothing the prelude passes: every check here holds
//! against a hostile bundle calling them directly.
//!
//! `deliver(kind, value)` is called with:
//!
//! - `"open"` and the subprotocol the server chose, `""` when none was offered;
//! - `"message"` and a string, or a new `ArrayBuffer` for a binary message;
//! - `"closed"` and [`closed_value`], once and last.
//!
//! From the moment `close` is called only `"closed"` comes. The session holds `deliver` until
//! then, so a socket needs no reference from JS to go on.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use dekto_core::http::{HttpError, HttpUrl, MAX_URL_BYTES};
use dekto_core::socket::{
    CloseCode, CloseReason, MAX_CLOSE_REASON_BYTES, MAX_MESSAGE_BYTES, MAX_PROTOCOL_BYTES,
    MAX_PROTOCOLS, MAX_SOCKETS, MessageData, SocketClose, SocketEnd, SocketMessage, SocketRequest,
    Subprotocols, failure_text,
};
use rquickjs::{Ctx, Function, IntoJs, Persistent, Value};

use super::Session;
use super::http_calls::{HttpKeys, bare_object, coded_error, element, headers, list, string};
use crate::properties::define_own;
use crate::socket::{
    SocketArrival, SocketBusy, SocketEvent, SocketEvents, SocketHandle, SocketHost, SocketLane,
    SocketToken,
};
use crate::web::bytes::{BytesError, copy_bytes};

/// The socket functions for the prelude. Their closures hold the keys weakly, as fetch's do:
/// the caller keeps those alive for the session. A call with fewer arguments than listed
/// throws the engine's own `TypeError`, which has no `code`.
pub(crate) struct SocketFunctions<'js> {
    /// `open(url, protocols, headers, deliver) -> token`, or throws: `busy` at [`MAX_SOCKETS`]
    /// or when the client can have no more, and what `fetch`'s `send` throws for the same
    /// reasons. `protocols` is an array of names, `headers` one that alternates names and
    /// values. A fault of the arguments is reported whether or not a socket could be had.
    pub(crate) open: Function<'js>,
    /// `send(token, data) -> number`: the bytes of `data`, a well-formed string, an
    /// `ArrayBuffer` or a `Uint8Array`. It throws `too_large` over [`MAX_MESSAGE_BYTES`], and
    /// `invalid_argument` for anything else, whatever the token. Nothing is sent when the
    /// session has no such socket; the prelude, which knows that, counts the bytes.
    pub(crate) send: Function<'js>,
    /// `close(token, code, reason) -> boolean`: `code` is a number an app may close with, or
    /// `null`, and then `reason` is `""`. It throws `invalid_argument`, or `too_large` for a
    /// reason over [`MAX_CLOSE_REASON_BYTES`], whatever the token. False when the session has no
    /// such socket; a second close of one is true and changes nothing.
    pub(crate) close: Function<'js>,
    /// `buffered(token) -> number | null`: [`SocketHandle::buffered`], `null` when the session
    /// has no such socket.
    pub(crate) buffered: Function<'js>,
}

/// Builds the socket functions of `state`'s session, opening sockets through `sockets`' host.
pub(crate) fn functions<'js>(
    ctx: &Ctx<'js>,
    state: &Rc<Session>,
    sockets: &crate::NativeSockets,
    keys: &Rc<HttpKeys>,
) -> rquickjs::Result<SocketFunctions<'js>> {
    let held = Held {
        keys: Rc::downgrade(keys),
        state: Rc::downgrade(state),
    };
    let host = sockets.host().cloned();
    let opens = held.clone();
    let open = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>,
              url: Value<'js>,
              protocols: Value<'js>,
              headers: Value<'js>,
              deliver: Value<'js>| {
            let (keys, state) = opens.upgrade()?;
            let parts = OpenParts {
                url,
                protocols,
                headers,
                deliver,
            };
            state.socket_open(&ctx, parts, host.as_ref(), &keys)
        },
    )?;
    let sends = held.clone();
    let send = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, token: Value<'js>, data: Value<'js>| {
            let (keys, state) = sends.upgrade()?;
            state.socket_send(&ctx, &token, data, &keys)
        },
    )?;
    let closes = held.clone();
    let close = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, token: Value<'js>, code: Value<'js>, reason: Value<'js>| {
            let (keys, state) = closes.upgrade()?;
            state.socket_close(&ctx, &token, &code, reason, &keys)
        },
    )?;
    let buffered = Function::new(ctx.clone(), move |ctx: Ctx<'js>, token: Value<'js>| {
        let (_, state) = held.upgrade()?;
        let handle = state.sockets.handle(&token);
        or_null(&ctx, handle.map(|handle| byte_count(handle.buffered())))
    })?;
    Ok(SocketFunctions {
        open,
        send,
        close,
        buffered,
    })
}

/// What the functions' closures hold, weakly: no reference cycle runs through the engine.
#[derive(Clone)]
struct Held {
    keys: Weak<HttpKeys>,
    state: Weak<Session>,
}

impl Held {
    fn upgrade(&self) -> rquickjs::Result<(Rc<HttpKeys>, Rc<Session>)> {
        self.keys
            .upgrade()
            .zip(self.state.upgrade())
            .ok_or(rquickjs::Error::Unknown)
    }
}

/// `open`'s arguments, not looked at yet.
struct OpenParts<'js> {
    url: Value<'js>,
    protocols: Value<'js>,
    headers: Value<'js>,
    deliver: Value<'js>,
}

/// One socket JS has, from `open` until its end is delivered.
struct Entry {
    deliver: Persistent<Function<'static>>,
    handle: Arc<dyn SocketHandle>,
}

/// A session's sockets: at most [`MAX_SOCKETS`], connecting and closing ones included.
pub(super) struct SocketCalls {
    lane: Arc<SocketLane>,
    entries: RefCell<HashMap<SocketToken, Entry>>,
    next: Cell<Option<SocketToken>>,
}

impl Default for SocketCalls {
    fn default() -> Self {
        Self {
            lane: Arc::default(),
            entries: RefCell::default(),
            next: Cell::new(Some(SocketToken::FIRST)),
        }
    }
}

impl SocketCalls {
    /// The handle of the socket `token` names, if JS has one by it. It is cloned out, so that
    /// no borrow is held while the client is called.
    fn handle(&self, token: &Value<'_>) -> Option<Arc<dyn SocketHandle>> {
        let token = token_of(token)?;
        let entries = self.entries.borrow();
        Some(Arc::clone(&entries.get(&token)?.handle))
    }

    /// Where the events of `token` go, a socket the lane just delivered one for.
    fn listener(&self, token: SocketToken) -> Persistent<Function<'static>> {
        let entries = self.entries.borrow();
        let Some(entry) = entries.get(&token) else {
            unreachable!("the lane holds events only of sockets JS has")
        };
        entry.deliver.clone()
    }

    /// Removes the socket `token`, whose end the lane just delivered.
    fn ended(&self, token: SocketToken) -> Entry {
        let Some(entry) = self.entries.borrow_mut().remove(&token) else {
            unreachable!("the lane holds events only of sockets JS has")
        };
        entry
    }

    /// Ends the session's sockets: the lane drops every event, waiting or later, and each
    /// server is told that this end goes away.
    pub(super) fn clear(&self) {
        self.lane.close();
        // Handles are called and persistent functions released outside the borrow.
        let entries = std::mem::take(&mut *self.entries.borrow_mut());
        for entry in entries.into_values() {
            go_away(&*entry.handle);
        }
    }
}

/// Closes a socket that JS can no longer close.
fn go_away(handle: &dyn SocketHandle) {
    handle.close(Some(SocketClose {
        code: CloseCode::GOING_AWAY,
        reason: CloseReason::default(),
    }));
}

impl Session {
    /// What happens to sockets arrives in `lane`.
    pub(crate) fn with_sockets(mut self, lane: Arc<SocketLane>) -> Self {
        self.sockets.lane = lane;
        self
    }

    fn socket_open<'js>(
        &self,
        ctx: &Ctx<'js>,
        parts: OpenParts<'js>,
        host: Option<&Arc<dyn SocketHost>>,
        keys: &HttpKeys,
    ) -> rquickjs::Result<f64> {
        self.http_admission()
            .map_err(|error| throw_socket(ctx, error))?;
        // First, because the constructor throws for these and for nothing that follows.
        let (request, deliver) = self.decoding(ctx, throw_socket, || decode(parts, keys))?;
        let admitted = host.ok_or(HttpError::Unavailable).and_then(|host| {
            if self.sockets.entries.borrow().len() >= MAX_SOCKETS {
                return Err(HttpError::Busy);
            }
            let token = self.sockets.next.get().ok_or(HttpError::TokenExhausted)?;
            Ok((host, token))
        });
        let (host, token) = admitted.map_err(|error| throw_socket(ctx, error))?;
        // The handle's shutdown closes the lane from another thread before JS stops.
        if !self.sockets.lane.admit(token) {
            return Err(throw_socket(ctx, HttpError::Stopped));
        }
        self.sockets.next.set(token.next());
        // The host runs no JS, and no borrow is held while it decides.
        let events = SocketEvents::new(self.sockets.lane.clone(), token);
        let handle = match host.open(request, events) {
            Ok(handle) => handle,
            Err(SocketBusy(events)) => {
                events.disarm();
                drop(self.sockets.lane.forget(token));
                return Err(throw_socket(ctx, HttpError::Busy));
            }
        };
        let deliver = Persistent::save(ctx, deliver);
        let previous = self
            .sockets
            .entries
            .borrow_mut()
            .insert(token, Entry { deliver, handle });
        debug_assert!(previous.is_none(), "tokens are never reused");
        Ok(token.number())
    }

    fn socket_send(
        &self,
        ctx: &Ctx<'_>,
        token: &Value<'_>,
        data: Value<'_>,
        keys: &HttpKeys,
    ) -> rquickjs::Result<f64> {
        // Reading it runs no bundle code, so the session goes on taking calls meanwhile.
        let message = match message(data, keys) {
            Ok(message) => message,
            Err(error) => return Err(throw_socket(ctx, self.recoverable(ctx, error)?)),
        };
        let bytes = byte_count(message.data().as_bytes().len());
        if let Some(handle) = self.sockets.handle(token) {
            handle.send(message);
        }
        Ok(bytes)
    }

    fn socket_close(
        &self,
        ctx: &Ctx<'_>,
        token: &Value<'_>,
        code: &Value<'_>,
        reason: Value<'_>,
        keys: &HttpKeys,
    ) -> rquickjs::Result<bool> {
        let close = match close(code, reason, keys) {
            Ok(close) => close,
            Err(error) => return Err(throw_socket(ctx, self.recoverable(ctx, error)?)),
        };
        let Some((token, handle)) = token_of(token).zip(self.sockets.handle(token)) else {
            return Ok(false);
        };
        // First, so that no message follows, whatever the client's thread is doing now. The
        // messages JS never takes keep their leases until the client knows why.
        let hushed = self.sockets.lane.hush(token);
        handle.close(close);
        drop(hushed);
        Ok(true)
    }

    /// Delivers `arrival`, which the session's lane just gave, in a native turn.
    pub(crate) fn deliver_socket(
        &self,
        ctx: &Ctx<'_>,
        arrival: SocketArrival,
    ) -> rquickjs::Result<()> {
        let SocketArrival { token, event } = arrival;
        let (deliver, kind, value) = match event {
            SocketEvent::Open { protocol } => {
                let protocol = protocol.unwrap_or_default();
                let value = rquickjs::String::from_str(ctx.clone(), &protocol)?.into_value();
                (self.sockets.listener(token), "open", value)
            }
            SocketEvent::Message { message, lease } => {
                let value = message_value(ctx, &message);
                // JS has its copy, or never will. The client may go on before JS looks at it.
                drop(message);
                drop(lease);
                (self.sockets.listener(token), "message", value?)
            }
            SocketEvent::Closed(end) => {
                // Gone before JS hears of it, so that its reaction can open the next one.
                let Entry { deliver, handle } = self.sockets.ended(token);
                if end == SocketEnd::Failed(HttpError::Crashed) {
                    // The client lost the events, which does not say that it lost the socket.
                    go_away(&*handle);
                }
                let value = closed_value(ctx, &end, handle.buffered())?;
                (deliver, "closed", value)
            }
        };
        deliver.restore(ctx)?.call((kind, value))
    }
}

/// Throws `error` as `fetch`'s functions do, in words that fit a socket.
fn throw_socket(ctx: &Ctx<'_>, error: HttpError) -> rquickjs::Error {
    match coded_error(ctx, error, failure_text(error).to_owned()) {
        Ok(value) => ctx.throw(value),
        Err(error) => error,
    }
}

/// The token JS passed, if it is a number one can be.
fn token_of(token: &Value<'_>) -> Option<SocketToken> {
    token.as_number().and_then(SocketToken::from_number)
}

/// Decodes what opens a socket, in the order of `open`'s arguments.
fn decode<'js>(
    parts: OpenParts<'js>,
    keys: &HttpKeys,
) -> Result<(SocketRequest, Function<'js>), HttpError> {
    let url = HttpUrl::new(string(parts.url, MAX_URL_BYTES, keys)?)?;
    let protocols = protocols(parts.protocols, keys)?;
    let headers = headers(parts.headers, keys)?;
    let deliver = parts
        .deliver
        .into_function()
        .ok_or(HttpError::InvalidArgument)?;
    Ok((SocketRequest::new(url, protocols, headers), deliver))
}

/// The subprotocols: a genuine array (never a proxy) of at most [`MAX_PROTOCOLS`] names, each
/// held to [`MAX_PROTOCOL_BYTES`] before it is copied. Every fault is `invalid_argument`, as the
/// standard has one error for them all.
fn protocols(value: Value<'_>, keys: &HttpKeys) -> Result<Subprotocols, HttpError> {
    let invalid = |_| HttpError::InvalidArgument;
    let (array, length) = list(value, MAX_PROTOCOLS).map_err(invalid)?;
    let names = (0..length)
        .map(|index| string(element(&array, index)?, MAX_PROTOCOL_BYTES, keys))
        .collect::<Result<Vec<_>, _>>()
        .map_err(invalid)?;
    Subprotocols::new(names.iter().map(String::as_str))
}

/// A message to send: a string, or a copy of the bytes of an `ArrayBuffer` or of those a
/// `Uint8Array` views now, refused over [`MAX_MESSAGE_BYTES`] before it is copied.
fn message(data: Value<'_>, keys: &HttpKeys) -> Result<SocketMessage, HttpError> {
    let data = if data.is_string() {
        MessageData::Text(string(data, MAX_MESSAGE_BYTES, keys)?)
    } else {
        let bytes = copy_bytes(&keys.bytes, &data, MAX_MESSAGE_BYTES);
        MessageData::Binary(bytes.map_err(|error| match error {
            BytesError::TooLarge { .. } => HttpError::TooLarge,
            // After an engine error its exception stays pending, so the caller sees it.
            BytesError::NotBytes | BytesError::Engine(_) => HttpError::InvalidArgument,
        })?)
    };
    SocketMessage::new(data)
}

/// What the app's close frame says: nothing for a `null` code, which a reason cannot come
/// without.
fn close(
    code: &Value<'_>,
    reason: Value<'_>,
    keys: &HttpKeys,
) -> Result<Option<SocketClose>, HttpError> {
    let reason = CloseReason::new(&string(reason, MAX_CLOSE_REASON_BYTES, keys)?)?;
    if code.is_null() {
        return if reason.as_str().is_empty() {
            Ok(None)
        } else {
            Err(HttpError::InvalidArgument)
        };
    }
    let code = code.as_number().ok_or(HttpError::InvalidArgument)?;
    if code.fract() != 0.0 || !(0.0..=f64::from(u16::MAX)).contains(&code) {
        return Err(HttpError::InvalidArgument);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an integral number in the u16 range converts exactly"
    )]
    let code = CloseCode::from_app(code as u16)?;
    Ok(Some(SocketClose { code, reason }))
}

/// A received message: a string, or a new `ArrayBuffer` whose bytes are a copy on the engine
/// heap, so the heap limit still bounds what JS keeps.
fn message_value<'js>(ctx: &Ctx<'js>, message: &SocketMessage) -> rquickjs::Result<Value<'js>> {
    match message.data() {
        MessageData::Text(text) => {
            rquickjs::String::from_str(ctx.clone(), text).map(rquickjs::String::into_value)
        }
        MessageData::Binary(bytes) => rquickjs::ArrayBuffer::new_copy(ctx.clone(), bytes)
            .map(rquickjs::ArrayBuffer::into_value),
    }
}

/// How a socket ended, `{code, reason, clean, error, message, buffered}` as own data properties
/// of an object without a prototype. The first three are the `close` event's. `error` is `null`
/// for a clean end, else [`HttpError::code`], and `message` is its [`failure_text`].
/// `buffered` is the last word on `bufferedAmount`, which the token no longer gives.
fn closed_value<'js>(
    ctx: &Ctx<'js>,
    end: &SocketEnd,
    buffered: usize,
) -> rquickjs::Result<Value<'js>> {
    let failure = match end {
        SocketEnd::Closed(_) => None,
        SocketEnd::Failed(error) => Some(error),
    };
    let object = bare_object(ctx)?;
    define_own(&object, "code", end.code())?;
    define_own(&object, "reason", end.reason())?;
    define_own(&object, "clean", failure.is_none())?;
    let error = failure.map(|error| error.code());
    define_own(&object, "error", or_null(ctx, error)?)?;
    let message = failure.map(|error| failure_text(*error));
    define_own(&object, "message", or_null(ctx, message)?)?;
    define_own(&object, "buffered", byte_count(buffered))?;
    Ok(object.into_value())
}

/// `value` in JS, where `None` is `null`: by itself it would convert to `undefined`.
fn or_null<'js>(ctx: &Ctx<'js>, value: Option<impl IntoJs<'js>>) -> rquickjs::Result<Value<'js>> {
    value.map_or_else(
        || Ok(Value::new_null(ctx.clone())),
        |value| value.into_js(ctx),
    )
}

/// A count of bytes as a JS number.
fn byte_count(bytes: usize) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a double holds every count below 2^53 exactly, and no app sends 8 PiB"
    )]
    let number = bytes as f64;
    number
}
