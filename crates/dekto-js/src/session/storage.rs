//! `__dekto.storage(request)`: the app's key-value storage, read and changed synchronously
//! on the JS thread through the process-wide [`Storage`] handle the runner passes in
//! [`Options::storage`](crate::Options::storage).
//!
//! The request is one of `{op: "get", keys}`, `{op: "set", keys, values}`,
//! `{op: "remove", keys}`, `{op: "clear"}`, `{op: "keys"}` and `{op: "persistent"}`, with
//! exactly those own keys, symbols and non-enumerable keys included, and never a proxy.
//! `keys` and `values` are genuine arrays with `Array.prototype` of well-formed strings, at
//! most [`MAX_ENTRIES`] long.
//! Every member and element is read once with `[[Get]]`, so a getter runs once, while the
//! request is still being decoded: a storage call from it is refused `reentrant`. Each
//! string's UTF-16 length is checked against what is left of the call's
//! [`MAX_CALL_BYTES`] (and a key's against [`MAX_KEY_BYTES`]) before it is converted.
//! Every getter has run before the store's lock is taken, so no JS runs while it is held,
//! and the result is built after the lock is released, as own data.

use std::rc::{Rc, Weak};

use dekto_core::HostApiError;
use dekto_storage::{
    CallError, Entry, MAX_CALL_BYTES, MAX_ENTRIES, MAX_KEY_BYTES, Storage, StorageError,
};
use rquickjs::{Atom, Ctx, Exception, Filter, Function, Object, Persistent, Value};

use super::{Ordering, Phase, ServiceKeys, Session, out_of_memory};
use crate::properties::define_own;

/// The longest op name, `"persistent"`, in UTF-8 bytes. A longer string names no op.
const LONGEST_OP: usize = "persistent".len();

/// Why a storage call was refused, with the stable code JS sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    /// A code every host service shares: `invalid_argument`, `too_large`, `reentrant` or
    /// `stopped`.
    Host(HostApiError),
    /// `storage_full`: the store would pass [`MAX_STORE_BYTES`](dekto_storage::MAX_STORE_BYTES)
    /// or [`MAX_ENTRIES`]. Defined here, as the module codes are, because no other host
    /// service has it.
    Full,
}

impl From<CallError> for Refusal {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Stopped => Self::Host(HostApiError::Stopped),
            CallError::Refused(
                StorageError::KeyTooLarge { .. } | StorageError::CallTooLarge { .. },
            ) => Self::Host(HostApiError::TooLarge),
            CallError::Refused(
                StorageError::StoreFull { .. } | StorageError::TooManyKeys { .. },
            ) => Self::Full,
        }
    }
}

impl Refusal {
    const fn code(self) -> &'static str {
        match self {
            Self::Host(error) => error.code(),
            Self::Full => "storage_full",
        }
    }

    /// The error's text, which names no key or value: those are the app's data.
    fn message(self) -> String {
        match self {
            Self::Host(error) => error.to_string(),
            Self::Full => "host API: storage_full".to_owned(),
        }
    }

    /// An `Error` whose `message` and `code` are own enumerable data properties, built as
    /// every host service builds its errors.
    fn error<'js>(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        let message = self.message();
        let exception = Exception::from_message(ctx.clone(), &message)?;
        define_own(exception.as_object(), "message", message)?;
        define_own(exception.as_object(), "code", self.code())?;
        Ok(exception.into_value())
    }

    fn throw(self, ctx: &Ctx<'_>) -> rquickjs::Error {
        match self.error(ctx) {
            Ok(value) => ctx.throw(value),
            Err(error) => error,
        }
    }
}

/// Why a request did not decode.
enum Undecoded {
    /// The request is malformed or too large; any exception a getter threw is discarded.
    Refused(Refusal),
    /// The engine itself failed (it ran out of memory, or was interrupted) and its
    /// exception is pending: it keeps unwinding, never turned into a refusal.
    Engine,
}

const fn invalid() -> Undecoded {
    Undecoded::Refused(Refusal::Host(HostApiError::InvalidArgument))
}

const fn too_large() -> Undecoded {
    Undecoded::Refused(Refusal::Host(HostApiError::TooLarge))
}

/// A decoded request.
enum Request {
    Get(Vec<String>),
    Set {
        keys: Vec<String>,
        values: Vec<String>,
    },
    Remove(Vec<String>),
    Clear,
    Keys,
    Persistent,
}

/// What a call gives JS, before it is built on the engine heap.
enum Answer {
    Values(Vec<Option<Box<str>>>),
    Keys(Vec<Box<str>>),
    Persistent(bool),
    Nothing,
}

/// Builds `__dekto.storage` over `storage`. It may be called before `acknowledge`.
pub(crate) fn function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    keys: Weak<ServiceKeys>,
    storage: Storage,
) -> rquickjs::Result<Function<'js>> {
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, request: rquickjs::function::Opt<Value<'js>>| {
            let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            // A missing request is refused like any other non-object, with a code.
            let request = request
                .0
                .unwrap_or_else(|| Value::new_undefined(ctx.clone()));
            state.storage(&ctx, request, &storage, &keys)
        },
    )
}

impl Session {
    /// Storage's admission: no acknowledgement or root is needed, so a session waiting for
    /// its acknowledgement takes calls; one that is decoding, stopped or stopping does not.
    fn storage_admission(&self) -> Result<(), HostApiError> {
        match &*self.phase.borrow() {
            Phase::Decoding | Phase::Acknowledging => Err(HostApiError::Reentrant),
            Phase::Stopped { .. } => Err(HostApiError::Stopped),
            Phase::Awaiting | Phase::Running if self.interrupt.load(Ordering::Acquire) => {
                Err(HostApiError::Stopped)
            }
            Phase::Awaiting | Phase::Running => Ok(()),
        }
    }

    /// `__dekto.storage(request)`: admits the call, decodes it, applies it to `storage`
    /// under one hold of its lock and returns the answer.
    ///
    /// # Errors
    ///
    /// Throws synchronously, with the documented `code`, for every refusal, having changed
    /// nothing; engine exceptions (memory exhaustion, interrupts) keep unwinding, and
    /// memory exhaustion stops the session.
    fn storage<'js>(
        &self,
        ctx: &Ctx<'js>,
        request: Value<'js>,
        storage: &Storage,
        keys: &ServiceKeys,
    ) -> rquickjs::Result<Value<'js>> {
        self.storage_admission()
            .map_err(|error| Refusal::Host(error).throw(ctx))?;
        let resume = if matches!(*self.phase.borrow(), Phase::Awaiting) {
            Phase::Awaiting
        } else {
            Phase::Running
        };
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = decode(request, keys);
        let request = match decoded {
            Ok(request) => request,
            Err(undecoded) => {
                // A getter's own exception is discarded for the refusal; the engine's
                // keeps unwinding, and memory exhaustion stops the session.
                let engine_failed = matches!(undecoded, Undecoded::Engine) && ctx.has_exception();
                let pending = ctx.catch();
                let exhausted = out_of_memory(ctx, &pending) && self.exhaust();
                if engine_failed || exhausted || pending.is_uncatchable_error() {
                    return Err(ctx.throw(pending));
                }
                if !self.stopped() {
                    *self.phase.borrow_mut() = resume;
                }
                let refusal = match undecoded {
                    Undecoded::Refused(refusal) => refusal,
                    Undecoded::Engine => Refusal::Host(HostApiError::InvalidArgument),
                };
                return Err(refusal.throw(ctx));
            }
        };
        if !self.stopped() {
            *self.phase.borrow_mut() = resume;
        }
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(Refusal::Host(HostApiError::Stopped).throw(ctx));
        }
        let answer = self
            .apply(request, storage)
            .map_err(|refusal| refusal.throw(ctx))?;
        match answer_value(ctx, answer) {
            Ok(value) => Ok(value),
            Err(rquickjs::Error::Exception) => {
                // Building the answer runs no JS, so only the engine can have thrown:
                // memory exhaustion stops the session, as for a module's result.
                let pending = ctx.catch();
                if out_of_memory(ctx, &pending) {
                    self.exhaust();
                }
                Err(ctx.throw(pending))
            }
            Err(error) => Err(error),
        }
    }

    /// Applies `request` to `storage`. The store re-checks this session's interrupt under
    /// its lock, so once a replaced session's interrupt is raised none of its calls can
    /// apply after a call of the session that replaced it.
    fn apply(&self, request: Request, storage: &Storage) -> Result<Answer, Refusal> {
        let interrupted = || self.interrupt.load(Ordering::Acquire);
        Ok(match request {
            Request::Get(keys) => Answer::Values(storage.get(&keys, interrupted)?),
            Request::Set { keys, values } => {
                let entries: Vec<Entry<'_>> = keys
                    .iter()
                    .zip(&values)
                    .map(|(key, value)| Entry { key, value })
                    .collect();
                storage.set(&entries, interrupted)?;
                Answer::Nothing
            }
            Request::Remove(keys) => {
                storage.remove(&keys, interrupted)?;
                Answer::Nothing
            }
            Request::Clear => {
                storage.clear(interrupted)?;
                Answer::Nothing
            }
            Request::Keys => Answer::Keys(storage.keys(interrupted)?),
            // A flag read: admission has already checked the session.
            Request::Persistent => Answer::Persistent(storage.is_persistent()),
        })
    }
}

/// The answer as JS receives it: a new array of strings and `null`s, a new array of
/// strings, a boolean or `undefined`. Every element is an own data property, so no
/// inherited setter runs.
fn answer_value<'js>(ctx: &Ctx<'js>, answer: Answer) -> rquickjs::Result<Value<'js>> {
    Ok(match answer {
        Answer::Values(values) => {
            let array = rquickjs::Array::new(ctx.clone())?;
            // One value per key of a genuine array, whose length is a u32.
            for (index, value) in (0_u32..).zip(values) {
                match value {
                    Some(value) => define_own(array.as_object(), index, &*value)?,
                    None => define_own(array.as_object(), index, Value::new_null(ctx.clone()))?,
                }
            }
            array.into_value()
        }
        Answer::Keys(keys) => {
            let array = rquickjs::Array::new(ctx.clone())?;
            // A store's keys take memory well beyond `u32::MAX` entries long before that
            // many could exist, so every index fits.
            for (index, key) in (0_u32..).zip(keys) {
                define_own(array.as_object(), index, &*key)?;
            }
            array.into_value()
        }
        Answer::Persistent(persistent) => Value::new_bool(ctx.clone(), persistent),
        Answer::Nothing => Value::new_undefined(ctx.clone()),
    })
}

/// Decodes a request: the own keys are checked before any member is read, then `op`,
/// then `keys` and `values`, each element of `keys` and then of `values` in order.
fn decode(request: Value<'_>, keys: &ServiceKeys) -> Result<Request, Undecoded> {
    // Checked before any other object operation, so no trap of a proxy runs.
    if request.is_proxy() || request.is_array() || request.is_function() {
        return Err(invalid());
    }
    let object = request.into_object().ok_or_else(invalid)?;
    let mut present = 0_u8;
    for key in object.own_keys::<Atom>(Filter::new().string().symbol()) {
        let key = Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        present |= if key == keys.op {
            1
        } else if key == keys.storage_keys {
            2
        } else if key == keys.storage_values {
            4
        } else {
            return Err(invalid());
        };
    }
    if present & 1 == 0 {
        return Err(invalid());
    }
    let mut decoder = Decoder { keys, used: 0 };
    // An op name longer than every valid one is not one, however long it is.
    let op = decoder.text(read(&object, &keys.op)?, LONGEST_OP).map_err(
        |undecoded| match undecoded {
            Undecoded::Refused(_) => invalid(),
            Undecoded::Engine => Undecoded::Engine,
        },
    )?;
    Ok(match (op.as_str(), present) {
        ("get", 3) => Request::Get(decoder.keys(read(&object, &keys.storage_keys)?)?),
        ("set", 7) => {
            let key_list = decoder.array(read(&object, &keys.storage_keys)?)?;
            let value_list = decoder.array(read(&object, &keys.storage_values)?)?;
            if key_list.length != value_list.length {
                return Err(invalid());
            }
            let keys = decoder.strings(&key_list, Some(MAX_KEY_BYTES))?;
            let values = decoder.strings(&value_list, None)?;
            Request::Set { keys, values }
        }
        ("remove", 3) => Request::Remove(decoder.keys(read(&object, &keys.storage_keys)?)?),
        ("clear", 1) => Request::Clear,
        ("keys", 1) => Request::Keys,
        ("persistent", 1) => Request::Persistent,
        _ => return Err(invalid()),
    })
}

fn read<'js>(
    object: &Object<'js>,
    key: &Persistent<Atom<'static>>,
) -> Result<Value<'js>, Undecoded> {
    key.clone()
        .restore(object.ctx())
        .and_then(|atom| object.get(atom))
        .map_err(|_| invalid())
}

/// A genuine array and the length it had when it was decoded.
struct List<'js> {
    array: Object<'js>,
    length: u32,
}

/// Decodes strings against one budget for the whole call: [`MAX_CALL_BYTES`] of keys and
/// values.
struct Decoder<'keys> {
    keys: &'keys ServiceKeys,
    /// The UTF-8 bytes of the keys and values decoded so far.
    used: usize,
}

impl Decoder<'_> {
    /// A list of keys.
    fn keys(&mut self, value: Value<'_>) -> Result<Vec<String>, Undecoded> {
        let list = self.array(value)?;
        self.strings(&list, Some(MAX_KEY_BYTES))
    }

    /// `value` as an array whose prototype is `Array.prototype`; never a proxy. Its length
    /// is read once: a getter that grows the array later is not seen, and one that shrinks
    /// it leaves `undefined` where an element was, which is refused.
    ///
    /// A length over [`MAX_ENTRIES`], the most keys a store holds, is `too_large` before any
    /// element is read. `[[Get]]` on a hole walks the prototype chain, where a bundle can put
    /// a proxy that answers every index with `""`, which charges nothing against the call's
    /// bytes: without this bound a sparse array of length 2^32 - 1 would be read element by
    /// element.
    fn array<'js>(&self, value: Value<'js>) -> Result<List<'js>, Undecoded> {
        if value.is_proxy() || !value.is_array() {
            return Err(invalid());
        }
        let array = value.into_object().ok_or_else(invalid)?;
        let prototype = self
            .keys
            .array_prototype
            .clone()
            .restore(array.ctx())
            .map_err(|_| invalid())?;
        if array.get_prototype().as_ref() != Some(&prototype) {
            return Err(invalid());
        }
        // A genuine array's `length` is an own data property no getter can replace.
        let length: Value = array.get("length").map_err(|_| invalid())?;
        let length = length.as_number().ok_or_else(invalid)?;
        if !(0.0..=f64::from(u32::MAX)).contains(&length) || length.fract() != 0.0 {
            return Err(invalid());
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an integral number in the u32 range converts exactly"
        )]
        let length = length as u32;
        if usize::try_from(length).map_or(true, |length| length > MAX_ENTRIES) {
            return Err(too_large());
        }
        Ok(List { array, length })
    }

    /// The elements of `list`, each a string of at most `cap` bytes (a key's cap, or none
    /// for a value) charged to the call.
    fn strings(&mut self, list: &List<'_>, cap: Option<usize>) -> Result<Vec<String>, Undecoded> {
        let mut strings = Vec::new();
        for index in 0..list.length {
            // A hole, or an element a getter removed, reads through the prototype chain:
            // `undefined` there is refused.
            let element: Value = list.array.get(index).map_err(|_| invalid())?;
            let left = MAX_CALL_BYTES - self.used;
            let text = self.text(element, cap.map_or(left, |cap| cap.min(left)))?;
            self.used += text.len();
            strings.push(text);
        }
        Ok(strings)
    }

    /// A well-formed string of at most `limit` UTF-8 bytes, `too_large` past it. Its UTF-16
    /// length is checked first: each code unit needs at least one byte, and converting an
    /// oversized wide string could exhaust the heap and stop the session instead. The copy
    /// is then at most three bytes per unit of `limit`.
    fn text(&self, value: Value<'_>, limit: usize) -> Result<String, Undecoded> {
        let string = value.into_string().ok_or_else(invalid)?;
        let ctx = string.ctx().clone();
        // An intrinsic captured before the bundle ran fails only when the engine does.
        let units: u32 = self
            .keys
            .length
            .clone()
            .restore(&ctx)
            .and_then(|function| function.call((string.clone(),)))
            .map_err(|_| Undecoded::Engine)?;
        if usize::try_from(units).map_or(true, |units| units > limit) {
            return Err(too_large());
        }
        let valid: bool = self
            .keys
            .well_formed
            .clone()
            .restore(&ctx)
            .and_then(|function| function.call((string.clone(),)))
            .map_err(|_| Undecoded::Engine)?;
        if !valid {
            return Err(invalid());
        }
        // When the engine cannot allocate the copy it leaves its exception pending, which
        // must keep unwinding rather than become `invalid_argument`.
        let text = string.to_string().map_err(|_| {
            if ctx.has_exception() {
                Undecoded::Engine
            } else {
                invalid()
            }
        })?;
        if text.len() > limit {
            return Err(too_large());
        }
        Ok(text)
    }
}
