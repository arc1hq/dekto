//! `__dekto.files(request)`: reading and replacing files the person picked, saved to or
//! dropped, and listing folders they picked (DLG-1), up to [`MAX_FILE_CALLS`] in flight per
//! session, on the session's [`FileHost`].
//!
//! Admission follows the other services: acknowledged, not reentrant, not stopped, fewer
//! than [`MAX_FILE_CALLS`] calls in flight (`busy`), a host present (`unavailable`) and a
//! token left (`token_exhausted`), all before a member of the request is read. The request
//! is then decoded ([`decode`]), its resolvers are stored under the call's token, and it is
//! submitted to the host, which returns at once. The Promise settles in a later native
//! turn: a text read resolves a string, a byte read a `Uint8Array` whose bytes are a copy
//! on the engine heap, a write `undefined`, a listing `{entries, total}` whose entries are
//! `{handle, name, kind, path}` as an open pick's are; a refusal rejects with its own
//! `code`.
//!
//! The request is `{op: "read", handle, text}` with `text` a boolean, or
//! `{op: "write", handle, text}` with `text` a string, or `{op: "write", handle, bytes}`
//! with `bytes` a `Uint8Array`, or `{op: "list", handle}`. Its own keys, symbols and
//! non-enumerable keys included, must be exactly those. A proxy, an array, a function or a
//! primitive is refused before any trap or getter runs, and the key set before any member
//! is read. Members are read once with `[[Get]]`, `op` first, then `handle`, then `text`
//! or `bytes`, so a getter runs once, while the session is decoding. `handle` is an
//! integer in `1..=2^32 - 1`. A written string's UTF-16 length is checked against
//! [`MAX_FILE_WRITE_BYTES`] before it is converted; a written `Uint8Array` is refused past
//! it before its bytes are copied, and copied once.

use std::rc::{Rc, Weak};
use std::sync::Arc;

use dekto_core::HostApiError;
use dekto_core::files::{
    FileHandle, FileOperation, FileRequest, FileResult, MAX_FILE_CALLS, MAX_FILE_WRITE_BYTES,
};
use rquickjs::{Atom, Ctx, Exception, Filter, Function, Object, Persistent, Promise, Value};

use super::{
    Ordering, Phase, PromiseResolvers, ServiceKeys, Session, dialog::picked, out_of_memory, read,
    service_string,
};
use crate::files::{Completion, FileBusy, FileError, FileHost, FileReply};
use crate::properties::define_own;
use crate::web::bytes::{BytesError, copy_bytes};

/// The longest op name, `"write"`, in UTF-8 bytes. A longer string names no op.
const LONGEST_OP: usize = "write".len();

/// A file request's member names and the intrinsics its bytes are copied with, captured
/// before the bundle runs.
pub(crate) struct FileKeys {
    handle: Persistent<Atom<'static>>,
    bytes: Persistent<Atom<'static>>,
    /// What a written `Uint8Array` is copied with.
    copy: crate::web::Keys,
}

impl FileKeys {
    pub(crate) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        let atom = |name: &str| -> rquickjs::Result<Persistent<Atom<'static>>> {
            Ok(Persistent::save(ctx, Atom::from_str(ctx.clone(), name)?))
        };
        Ok(Self {
            handle: atom("handle")?,
            bytes: atom("bytes")?,
            copy: crate::web::Keys::new(ctx)?,
        })
    }
}

/// Builds `__dekto.files` over `files`' host. Its closure holds the keys weakly; the
/// caller keeps them for the session, so no reference cycle runs through the engine.
pub(crate) fn function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    keys: Weak<ServiceKeys>,
    file_keys: Weak<FileKeys>,
    files: &crate::NativeFiles,
) -> rquickjs::Result<Function<'js>> {
    let host = files.host().cloned();
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, request: rquickjs::function::Opt<Value<'js>>| {
            let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            let file_keys = file_keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            // A missing request is refused like any other non-object, with a code.
            let request = request
                .0
                .unwrap_or_else(|| Value::new_undefined(ctx.clone()));
            state.files(&ctx, request, host.as_ref(), &keys, &file_keys)
        },
    )
}

impl Session {
    /// File completions arrive in `lane`; the session closes it when it clears its
    /// services.
    pub(crate) fn with_files(mut self, lane: Arc<crate::files::ReplyLane>) -> Self {
        self.file_replies = lane;
        self
    }

    /// Admits, decodes and submits one file call.
    ///
    /// # Errors
    /// Throws synchronously, with the documented `code`, for every refusal, having
    /// reserved nothing; engine exceptions (memory exhaustion, interrupts) keep
    /// unwinding, and memory exhaustion stops the session.
    pub(super) fn files<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        host: Option<&Arc<dyn FileHost>>,
        keys: &ServiceKeys,
        file_keys: &FileKeys,
    ) -> rquickjs::Result<Promise<'js>> {
        let busy = self.file_resolvers.len() >= MAX_FILE_CALLS;
        if let Some(error) = self.admission(busy) {
            return Err(throw_file(ctx, error.into()));
        }
        let Some(host) = host else {
            return Err(throw_file(ctx, HostApiError::Unavailable.into()));
        };
        let Some(id) = self.next_file.get() else {
            return Err(throw_file(ctx, HostApiError::TokenExhausted.into()));
        };
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = decode(value, keys, file_keys);
        if !self.stopped() {
            *self.phase.borrow_mut() = Phase::Running;
        }
        let request = match decoded {
            Ok(request) => request,
            Err(error) => {
                // A getter's own exception is discarded for the refusal; the engine's
                // keeps unwinding, and memory exhaustion stops the session.
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
                    return Err(ctx.throw(pending));
                }
                return Err(throw_file(ctx, error.into()));
            }
        };
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(throw_file(ctx, HostApiError::Stopped.into()));
        }
        let (promise, resolve, reject) = Promise::new(ctx)?;
        self.file_resolvers.insert(
            id,
            PromiseResolvers {
                resolve: Persistent::save(ctx, resolve),
                reject: Persistent::save(ctx, reject),
            },
        );
        self.next_file.set(id.next());
        let reply = FileReply::new(self.file_replies.clone(), id, &request.operation);
        // The host runs no JS, and no borrow is held while it decides.
        if let Err(FileBusy(reply)) = host.submit(request, reply) {
            reply.disarm();
            drop(self.file_resolvers.remove(id));
            return Err(throw_file(ctx, HostApiError::Busy.into()));
        }
        Ok(promise)
    }

    /// Settles the call a completion answers. Its resolvers are released first, so a
    /// reaction can make the next call.
    pub(crate) fn complete_file(
        &self,
        ctx: &Ctx<'_>,
        completion: Completion,
    ) -> rquickjs::Result<()> {
        // Every token on the lane was admitted with resolvers (a call the host refused
        // was disarmed and queues nothing), completes once, and the lane closes whenever
        // the resolvers are cleared.
        let Some(resolvers) = self.file_resolvers.remove(completion.id) else {
            unreachable!("each file completion owns its call's resolvers")
        };
        let (success, built) = match completion.outcome {
            Ok(result) => (true, result_value(ctx, result)),
            Err(error) => (false, file_error(ctx, error)),
        };
        self.settle(ctx, resolvers, success, built)
    }
}

/// A text read resolves a string, a byte read a `Uint8Array` copied onto the engine heap
/// (so the heap limit bounds what JS keeps), a write `undefined`, a listing
/// `{entries, total}` with its entries in the folder's name order. Every field is own data,
/// so no inherited setter runs.
fn result_value<'js>(ctx: &Ctx<'js>, result: FileResult) -> rquickjs::Result<Value<'js>> {
    match result {
        FileResult::Text(text) => {
            rquickjs::String::from_str(ctx.clone(), &text).map(rquickjs::String::into_value)
        }
        FileResult::Bytes(bytes) => rquickjs::TypedArray::<u8>::new_copy(ctx.clone(), &bytes)
            .map(rquickjs::TypedArray::into_value),
        FileResult::Written => Ok(Value::new_undefined(ctx.clone())),
        FileResult::Listing { entries, total } => {
            let array = rquickjs::Array::new(ctx.clone())?;
            // At most `MAX_LIST_ENTRIES` entries, which the reply checked, so every index
            // fits.
            for (index, entry) in (0_u32..).zip(&entries) {
                define_own(array.as_object(), index, picked(ctx, entry)?)?;
            }
            let listing = Object::new(ctx.clone())?;
            define_own(&listing, "entries", array)?;
            define_own(&listing, "total", total)?;
            Ok(listing.into_value())
        }
    }
}

/// The rejection: an `Error` whose `message` (never a path) and `code` are own enumerable
/// data properties, built as every host service builds its errors.
fn file_error<'js>(ctx: &Ctx<'js>, error: FileError) -> rquickjs::Result<Value<'js>> {
    let message = error.to_string();
    let exception = Exception::from_message(ctx.clone(), &message)?;
    define_own(exception.as_object(), "message", message)?;
    define_own(exception.as_object(), "code", error.code())?;
    Ok(exception.into_value())
}

fn throw_file(ctx: &Ctx<'_>, error: FileError) -> rquickjs::Error {
    match file_error(ctx, error) {
        Ok(value) => ctx.throw(value),
        Err(error) => error,
    }
}

const fn invalid() -> HostApiError {
    HostApiError::InvalidArgument
}

/// The own keys a request has, one bit each.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Present(u8);

impl Present {
    const OP: u8 = 1;
    const HANDLE: u8 = 1 << 1;
    const TEXT: u8 = 1 << 2;
    const BYTES: u8 = 1 << 3;

    /// `op`, `handle` and `text`: a read, or a write of a string.
    const WITH_TEXT: Self = Self(Self::OP | Self::HANDLE | Self::TEXT);
    /// `op`, `handle` and `bytes`: a write of a `Uint8Array`.
    const WITH_BYTES: Self = Self(Self::OP | Self::HANDLE | Self::BYTES);
    /// `op` and `handle` alone: a listing.
    const BARE: Self = Self(Self::OP | Self::HANDLE);
}

/// Decodes and checks one request. On an error a getter's own exception, or the engine's
/// (memory exhaustion, an interrupt), may be pending; the caller decides which keeps
/// unwinding.
///
/// # Errors
/// `invalid_argument` for a malformed request and `too_large` for a write over
/// [`MAX_FILE_WRITE_BYTES`].
pub(super) fn decode(
    value: Value<'_>,
    keys: &ServiceKeys,
    file_keys: &FileKeys,
) -> Result<FileRequest, HostApiError> {
    // Checked before any other object operation, so no trap of a proxy runs.
    if value.is_proxy() || value.is_array() || value.is_function() {
        return Err(invalid());
    }
    let object = value.into_object().ok_or_else(invalid)?;
    let present = present(&object, keys, file_keys)?;
    if ![Present::WITH_TEXT, Present::WITH_BYTES, Present::BARE].contains(&present) {
        return Err(invalid());
    }
    let op = service_string(read(&object, &keys.op)?, LONGEST_OP, keys).map_err(|_| invalid())?;
    let handle = handle(&read(&object, &file_keys.handle)?)?;
    let operation = match op.as_str() {
        "read" if present == Present::WITH_TEXT => {
            let text = read(&object, &keys.text)?.as_bool().ok_or_else(invalid)?;
            if text {
                FileOperation::ReadText
            } else {
                FileOperation::ReadBytes
            }
        }
        "write" if present == Present::WITH_TEXT => FileOperation::WriteText(service_string(
            read(&object, &keys.text)?,
            MAX_FILE_WRITE_BYTES,
            keys,
        )?),
        "write" if present == Present::WITH_BYTES => {
            FileOperation::WriteBytes(bytes(&read(&object, &file_keys.bytes)?, file_keys)?)
        }
        "list" if present == Present::BARE => FileOperation::List,
        _ => return Err(invalid()),
    };
    let request = FileRequest { handle, operation };
    request.validate()?;
    Ok(request)
}

/// The request's own keys, refusing any key no op takes. Reads no member.
fn present(
    object: &Object<'_>,
    keys: &ServiceKeys,
    file_keys: &FileKeys,
) -> Result<Present, HostApiError> {
    let mut present = 0_u8;
    for key in object.own_keys::<Atom>(Filter::new().string().symbol()) {
        let key = Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        present |= if key == keys.op {
            Present::OP
        } else if key == file_keys.handle {
            Present::HANDLE
        } else if key == keys.text {
            Present::TEXT
        } else if key == file_keys.bytes {
            Present::BYTES
        } else {
            return Err(invalid());
        };
    }
    Ok(Present(present))
}

/// A handle: an integral number in `1..=2^32 - 1`, the only numbers a handle can be.
/// Whether it names a live file is the host's question.
fn handle(value: &Value<'_>) -> Result<FileHandle, HostApiError> {
    let number = value.as_number().ok_or_else(invalid)?;
    if number.fract() != 0.0 || !(1.0..=f64::from(u32::MAX)).contains(&number) {
        return Err(invalid());
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an integral number in 1..=u32::MAX converts exactly"
    )]
    FileHandle::new(number as u32).ok_or_else(invalid)
}

/// A copy of the bytes a `Uint8Array` (never a proxy, an `ArrayBuffer` or another typed
/// array) views now, refused `too_large` past [`MAX_FILE_WRITE_BYTES`] before anything is
/// allocated.
pub(super) fn bytes(value: &Value<'_>, file_keys: &FileKeys) -> Result<Vec<u8>, HostApiError> {
    // Reading the class runs nothing; the proxy check comes first so no trap runs.
    let viewed = !value.is_proxy()
        && value
            .as_object()
            .is_some_and(|object| object.as_typed_array::<u8>().is_some());
    if !viewed {
        return Err(invalid());
    }
    match copy_bytes(&file_keys.copy, value, MAX_FILE_WRITE_BYTES) {
        Ok(bytes) => Ok(bytes),
        Err(BytesError::TooLarge { .. }) => Err(HostApiError::TooLarge),
        // After an engine error its exception stays pending, so the caller's heap policy
        // sees it.
        Err(BytesError::NotBytes | BytesError::Engine(_)) => Err(invalid()),
    }
}
