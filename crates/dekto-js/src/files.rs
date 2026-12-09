//! App file access (host interface 9, DLG-1): the [`FileHost`] a `__dekto.files` call leaves
//! the JS thread through, and the [`FileReply`] its result comes back through.
//!
//! Everything here is engine-neutral owned data: a call is a checked
//! [`dekto_core::files::FileRequest`] on a handle, a result is a
//! [`dekto_core::files::FileResult`] or a [`FileError`], and a reply is an endpoint any
//! thread can complete. Promise resolvers stay on the JS thread, keyed by the call's
//! token, and never cross threads.

use std::fmt;
use std::sync::Arc;

use dekto_core::files::{FileOperation, FileRequest, FileResult};
use dekto_core::{HostApiError, HostApiReplyError};

use crate::lane::{self, Armed, Crash, Ledger};

/// The file worker one session's `__dekto.files` submits to, or none.
///
/// [`NativeFiles::default`] has none: every call is refused `unavailable` before anything
/// is decoded, so an embedder that gives none is unaffected. Clones share one host.
#[derive(Clone, Default)]
pub struct NativeFiles {
    host: Option<Arc<dyn FileHost>>,
}

impl NativeFiles {
    /// Calls go to `host`.
    #[must_use]
    pub fn new(host: Arc<dyn FileHost>) -> Self {
        Self { host: Some(host) }
    }

    /// The host calls are submitted to; `None` refuses them all `unavailable`.
    pub(crate) fn host(&self) -> Option<&Arc<dyn FileHost>> {
        self.host.as_ref()
    }
}

impl fmt::Debug for NativeFiles {
    /// Says whether a host is present; the host is not shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NativeFiles")
            .field("available", &self.host.is_some())
            .finish_non_exhaustive()
    }
}

/// Where one session's file calls go: native code, usually a queue with a worker thread
/// behind it that holds the session's handle table.
///
/// The JS thread calls [`submit`](Self::submit) while JS waits, so it must return at once:
/// it may hand the call to a queue and must never do file I/O, wait for a full queue or
/// wait for a worker.
pub trait FileHost: Send + Sync {
    /// Takes `request`, already admitted and checked with
    /// [`FileRequest::validate`], and its `reply`. The host completes `reply` from any
    /// thread, once; a reply dropped without completion rejects the call `io_failed`.
    /// Whether the handle names a file and carries the right is the host's question.
    ///
    /// # Errors
    ///
    /// [`FileBusy`] holding `reply`, unchanged, when the host cannot take another call
    /// now; JS then refuses the call `busy` and the reply is never delivered.
    fn submit(&self, request: FileRequest, reply: FileReply) -> Result<(), FileBusy>;
}

/// The reply a [`FileHost`] hands back with a refusal, for JS to disarm.
#[derive(Debug)]
pub struct FileBusy(pub FileReply);

/// Why a file call failed, as JS sees it: a rejected `Error` whose `code` is the
/// variant's and whose `message` is its `Display`, which never names a file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileError {
    /// One of the codes every host service shares, such as `not_found`, `not_a_file`,
    /// `permission_denied`, `too_large`, `invalid_utf8` or `stopped`; its message is the
    /// error's own.
    #[error(transparent)]
    Host(HostApiError),
    /// `io_failed`: any other OS error. The message names the error's kind, such as
    /// "permission denied" or "storage full", and never a path.
    #[error("{failed} ({0})", failed = HostApiError::IoFailed)]
    Io(std::io::ErrorKind),
}

impl FileError {
    /// The stable code JS sees.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Host(error) => error.code(),
            Self::Io(_) => HostApiError::IoFailed.code(),
        }
    }
}

impl From<HostApiError> for FileError {
    fn from(error: HostApiError) -> Self {
        Self::Host(error)
    }
}

/// A file call's token, unique within its session and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CallId(u64);

impl CallId {
    pub(crate) const FIRST: Self = Self(1);

    /// The next token, or `None` once tokens cannot advance without wrapping.
    pub(crate) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// One completed call, as JS takes it.
#[derive(Debug)]
pub(crate) struct Completion {
    pub(crate) id: CallId,
    pub(crate) outcome: Result<FileResult, FileError>,
}

impl Crash for Completion {
    type Token = CallId;

    /// A reply dropped uncompleted: native lost the call, which JS sees as `io_failed`.
    fn crashed(id: CallId) -> Self {
        Self {
            id,
            outcome: Err(FileError::Host(HostApiError::IoFailed)),
        }
    }
}

/// Completions pass uncounted: each admitted call has one reply, which completes at most
/// once, and JS admits at most [`MAX_FILE_CALLS`](dekto_core::files::MAX_FILE_CALLS)
/// calls at a time.
#[derive(Default)]
pub(crate) struct Uncounted;

impl Ledger<Completion> for Uncounted {
    type Refusal = std::convert::Infallible;

    fn admit(&mut self, _: &Completion) -> Result<(), Self::Refusal> {
        Ok(())
    }

    fn taken(&mut self, _: &Completion) {}
}

/// One session's file completions, in the order they were completed, until JS takes them.
pub(crate) type ReplyLane = lane::Lane<Completion, Uncounted>;

/// The completion endpoint of one file call. Any thread may complete it, and completing
/// never waits for JS: the result waits in its session's queue until JS takes it in a
/// later native turn.
///
/// It completes exactly once: [`complete`](Self::complete) takes it by value, and dropping
/// it uncompleted rejects the call `io_failed`. So a lost endpoint never leaves JS waiting,
/// nor holds one of the session's
/// [`MAX_FILE_CALLS`](dekto_core::files::MAX_FILE_CALLS) slots for good. A completion for
/// a session that has ended is dropped.
pub struct FileReply {
    armed: Armed<Completion, Uncounted>,
    /// The call's operation, a write's payload left out: what a result is checked against.
    shape: FileOperation,
}

impl FileReply {
    pub(crate) fn new(lane: Arc<ReplyLane>, id: CallId, operation: &FileOperation) -> Self {
        let shape = match operation {
            FileOperation::ReadText => FileOperation::ReadText,
            FileOperation::ReadBytes => FileOperation::ReadBytes,
            FileOperation::WriteText(_) => FileOperation::WriteText(String::new()),
            FileOperation::WriteBytes(_) => FileOperation::WriteBytes(Vec::new()),
            FileOperation::List => FileOperation::List,
        };
        Self {
            armed: Armed::new(lane, id),
            shape,
        }
    }

    /// Completes the call: `Ok` resolves it with the result's value (a string, a
    /// `Uint8Array` copied onto the engine heap, or `undefined` for a write), `Err`
    /// rejects it with the error's code. The result is checked against the call's
    /// operation with [`FileResult::validate`] on the completing thread first.
    ///
    /// # Errors
    ///
    /// The [`HostApiReplyError`] of a result that does not answer the call's operation
    /// (`Kind`) or reads more than
    /// [`MAX_FILE_READ_BYTES`](dekto_core::files::MAX_FILE_READ_BYTES) (`TooLarge`): native
    /// broke its contract, and JS sees the call rejected `io_failed`. The endpoint is
    /// consumed either way.
    pub fn complete(self, result: Result<FileResult, FileError>) -> Result<(), HostApiReplyError> {
        let checked = match &result {
            Ok(value) => value.validate(&self.shape),
            Err(_) => Ok(()),
        };
        let outcome = match checked {
            Ok(()) => result,
            Err(_) => Err(FileError::Host(HostApiError::IoFailed)),
        };
        self.armed.complete(|id| Completion { id, outcome });
        checked
    }

    /// Drops the endpoint without completing it, for a call JS never admitted.
    pub(crate) fn disarm(self) {
        self.armed.disarm();
    }
}

impl fmt::Debug for FileReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FileReply")
            .field("id", &self.armed.token())
            .field("operation", &self.shape)
            .finish_non_exhaustive()
    }
}
