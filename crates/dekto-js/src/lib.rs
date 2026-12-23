//! Dedicated JavaScript thread with engine-independent, owned native transport.
mod decode;
mod encode;
mod files;
mod properties;
mod quit;
mod scheduler;
use scheduler::{Scheduler, Source};

mod diagnostics;
mod heap_probe;
mod host;
mod http;
mod lane;
mod log;
mod module;
mod notification;
mod refresh;
mod reserve;
mod runtime;
mod session;
mod socket;
mod transport;
mod updates;
mod watchdog;
mod web;
use dekto_core::{Acknowledgement, ApplyError, Batch, Event, Startup};
use diagnostics::{RejectionGuard, Rejections, checked, drain};
pub use files::{FileBusy, FileError, FileHost, FileReply, NativeFiles};
use host::{deliver, install};
pub use http::{HttpBody, HttpBusy, HttpHost, HttpReply, HttpTicket, NativeHttp};
pub use log::{
    ENTRY_OVERHEAD_BYTES, MAX_FIXED_PAYLOAD_BYTES, MAX_TAIL_BYTES, MAX_TAIL_KEYS,
    SEALED_STATE_BYTES,
};
pub use module::{
    Busy, CallParts, ModuleCall, ModuleEvents, ModuleHost, ModuleReply, NativeModules,
};
pub use notification::{NotificationReply, NotificationResponseError, NotificationResponses};
pub use quit::QuitRequests;
pub use refresh::{MAX_REFRESH_RESULT_BYTES, Refresh, RefreshError, Refreshes};
use reserve::{Reserve, ReserveGuard};
use rquickjs::{Context, Ctx, Exception, Function, Object, Persistent, Runtime, Value};
use runtime::run;
use session::Session;
pub use socket::{NativeSockets, SocketBusy, SocketEvents, SocketHandle, SocketHost};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
pub use transport::{ClipboardReply, DialogReply, Handle, LinkReply, spawn};
use transport::{Clock, Message};
pub use updates::{
    Apply, MAX_STATUS_SEQUENCE, PackageKind, RunningPackage, UpdateCheck, UpdateFeed, UpdateStatus,
    UpdateStatusError,
};
use watchdog::Watchdog;

/// The version of the host interface this engine provides, which `docs/host.md` defines.
///
/// Version 7 is version 6 plus `__dekto.storage` (app key-value storage) and the web
/// globals the prelude defines before the bundle runs: `Event`, `EventTarget`,
/// `AbortController`, `AbortSignal`, `URL`, `URLSearchParams`, `TextEncoder`,
/// `TextDecoder`, `fetch`, `Headers`, `Request` and `Response`. `dekto dev`, `dekto
/// package` and update packages refuse a runner of another version, so a bundle that uses
/// them reaches an older runner only through a bare run, where the `@dekto/core` facade finds no
/// `storage` and throws `unavailable`.
///
/// Version 8 is version 7 with an environment per window root (MW-1): `getEnvironment`
/// takes an optional root, defaulting to the startup root and throwing `invalid_argument`
/// for a root no snapshot has reached, and the environment listener receives the
/// snapshots of every root.
///
/// Version 9 is version 8 plus `__dekto.dialog` (DLG-1): one open or save panel per
/// session at a time, as a sheet on the window of the request's root, answered with file
/// handles, never paths unless native grants them. Every batch-2 member (dialogs, files,
/// notifications) lands under this one number: version 9 also has
/// `__dekto.notifications` and `__dekto.listenNotifications` (NTF-1), up to
/// `MAX_PENDING_NOTIFICATION_REQUESTS` notification calls in flight per session and the
/// clicks native posts through [`Handle::notification_responses`]; and `__dekto.files`
/// (DLG-1), up to `MAX_FILE_CALLS` reads and whole-file replaces in flight per session on
/// handles the person picked, saved to or dropped, through [`Options::files`].
///
/// Version 10 is version 9 plus `__dekto.quitRequests` (QUIT-2), with which the app sets the
/// one listener that decides whether it may quit when the person asks, through
/// [`Handle::quit_requests`], the globals of `web/load.js`, which load when a bundle first
/// reads one of them (the streams, `crypto` with `Crypto`, `Blob`, `File` and `FormData`, and
/// `structuredClone`), and a `fetch` that resolves at a response's head and whose
/// `response.body` is a stream.
pub const HOST_INTERFACE_VERSION: u32 = 10;

/// Engine heap and execution-stack budgets, in bytes, and the ordered event capacity.
///
/// Latest-value events (`change_text`, image lifecycle and `value_change`) are not counted
/// against `message_capacity`. They are bounded by fixed budgets: at most
/// [`SEALED_STATE_BYTES`] of values waiting in front of ordered events, and at most
/// [`MAX_TAIL_KEYS`] keys and [`MAX_TAIL_BYTES`] bytes after the newest one. Each value is
/// charged its payload plus [`ENTRY_OVERHEAD_BYTES`].
#[derive(Debug, Clone)]
pub struct Limits {
    /// `QuickJS` heap ceiling; host-side batches are governed by protocol budgets.
    /// Up to 64 KiB of it (at most a sixteenth) is held back from the bundle so that
    /// the engine can always stop JS, however full the bundle leaves the rest.
    pub memory_bytes: usize,
    /// Maximum engine stack usage (at most 1 MiB), below the 4 MiB OS thread stack.
    pub stack_bytes: usize,
    /// Maximum queued ordered events. Delivery never waits for JS.
    pub message_capacity: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: 128 * 1024 * 1024,
            // Unoptimised QuickJS interpreter frames need about 630 KiB for the
            // test bench's React commit traversal; release needs less than 90 KiB.
            stack_bytes: if cfg!(debug_assertions) {
                1024 * 1024
            } else {
                512 * 1024
            },
            message_capacity: 1024,
        }
    }
}

impl Limits {
    /// Development budgets with a 256 MiB heap for React's debug data and transient
    /// work. Stack and event budgets match the production defaults.
    #[must_use]
    pub fn development() -> Self {
        Self {
            memory_bytes: 256 * 1024 * 1024,
            ..Self::default()
        }
    }
}

/// One classic script and the already-registered native roots it receives.
#[derive(Debug, Clone)]
pub struct Options {
    /// Classic-script source evaluated exactly once.
    pub source: String,
    /// Source filename included in stack traces.
    pub name: String,
    /// Frozen startup data installed before evaluation.
    pub startup: Startup,
    /// Configurable resource budgets.
    pub limits: Limits,
    /// The session's update status, read before evaluation and delivered on each change.
    pub updates: UpdateFeed,
    /// The native modules JS lists as `__dekto.modules` and calls with `__dekto.module`.
    pub modules: NativeModules,
    /// The HTTP client app `fetch` submits to; the default has none, and every request is
    /// refused `unavailable`.
    pub http: NativeHttp,
    /// The client app sockets are opened by; the default has none, and every socket is refused
    /// `unavailable`.
    pub sockets: NativeSockets,
    /// The file worker `__dekto.files` submits to, holding the session's handle table; the
    /// default has none, and every call is refused `unavailable`.
    pub files: NativeFiles,
    /// The app's key-value store, which `__dekto.storage` reads and changes; the runner
    /// passes one handle to every session of the process. [`Options::memory_storage`] gives
    /// one for a run that cannot persist.
    pub storage: dekto_storage::Storage,
    /// Whether [`Handle::refreshes`] takes scripts to evaluate in the running context, which
    /// only a development command needs. False, the value of every production run, refuses
    /// each one without evaluating anything; it cannot change once the runtime is spawned.
    pub refresh: bool,
    /// Test builds only: where `crypto` gets its bytes, for the tests of what it does with
    /// known ones and without any. Every other build reads the operating system's.
    #[cfg(test)]
    pub(crate) random: web::random::Source,
}

impl Options {
    /// A new, empty store whose changes last only as long as the process, for
    /// [`Options::storage`] when the run names no place to keep them
    /// ([`MemoryReason::NoLocation`](dekto_storage::MemoryReason::NoLocation)). Each call
    /// gives a separate store.
    #[must_use]
    pub fn memory_storage() -> dekto_storage::Storage {
        dekto_storage::Storage::memory(
            dekto_storage::MemoryReason::NoLocation,
            dekto_storage::Map::new(),
        )
    }
}

/// Console methods preserve their declared level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsoleLevel {
    /// console.log.
    Log,
    /// console.info.
    Info,
    /// console.warn.
    Warn,
    /// console.error.
    Error,
    /// console.debug.
    Debug,
}

/// Why a runtime ceased delivering events and accepting commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StopReason {
    /// Explicit shutdown or last handle dropped.
    Shutdown,
    /// Invalid batch input.
    Decode {
        /// Where in the batch it is and what is wrong there, as the bundle was told; for a
        /// batch over `MAX_OPS`, how many operations it needed instead.
        message: String,
    },
    /// Unsupported acknowledgement version.
    Version {
        /// The version the runtime speaks.
        expected: u32,
        /// The version the bundle acknowledged.
        actual: u32,
    },
    /// Renderer rejected an owned batch.
    Apply,
    /// Engine or host installation failed.
    Engine {
        /// What failed.
        message: String,
    },
    /// The engine heap reached its limit. `QuickJS` could not allocate, or could not
    /// even allocate the error describing the failure, so the bundle's state is
    /// unknown and no further JS runs. The last applied native tree stays on screen.
    /// Also reported when a native stop interrupts running JS whose heap had no
    /// headroom left, which is how a bundle that swallowed every failure ends.
    OutOfMemory {
        /// The configured [`Limits::memory_bytes`] that was reached.
        limit_bytes: usize,
    },
}

/// Owned output delivered synchronously on the JS thread. The sink must return promptly.
#[derive(Debug)]
pub enum Output {
    /// Successful protocol acknowledgement.
    Acknowledged(Acknowledgement),
    /// Complete decoded commit; no partial batch is emitted.
    Batch(Batch),
    /// Owned service request; emits no commit or tree mutation.
    AlertRequest(dekto_core::AlertRequest),
    /// Owned clipboard command and its reliable completion endpoint; emits no batch.
    /// `Debug` shows the text's byte length only, never its contents.
    ClipboardRequest {
        /// Validated native-owned command.
        command: dekto_core::ClipboardCommand,
        /// Complete with submission on queue refusal, or with the backend result.
        reply: ClipboardReply,
    },
    /// Owned linking command and its reliable completion endpoint; emits no batch.
    /// `Debug` shows the URL's byte length only, never its contents.
    LinkRequest {
        /// Validated native-owned command.
        command: dekto_core::LinkCommand,
        /// Complete with submission on queue refusal, or with the backend result.
        reply: LinkReply,
    },
    /// Owned open or save dialog command and its reliable completion endpoint; emits no
    /// batch. The root is any identity below `dekto_core::FIRST_NODE_ID`: whether its
    /// window is open is native's question.
    DialogRequest {
        /// Validated native-owned command.
        command: DialogCommand,
        /// Complete with submission on queue refusal, or with the panel's outcome.
        reply: DialogReply,
    },
    /// Owned notification call and its completion endpoint; emits no batch. Notifications
    /// are app-wide, so the command names no root.
    NotificationRequest {
        /// Validated native-owned command.
        command: dekto_core::NotificationCommand,
        /// Complete with the system's answer; dropped uncompleted it rejects
        /// `notification_failed`.
        reply: NotificationReply,
    },
    /// The app's own appearance, from `__dekto.setColorScheme`: `Some` forces light or
    /// dark, `None` follows the system again. Sent only when it differs from the
    /// session's previous request, and never acknowledged: the effective appearance
    /// reaches JS later in an environment snapshot.
    ColorScheme(Option<dekto_core::ColorScheme>),
    /// Whether the app has a listener for the person's requests to quit, from
    /// `__dekto.quitRequests`. Sent only when it changes; a session starts with none. A
    /// listener that one task takes away and replaces is not reported gone. Once the runtime
    /// has stopped it has none, whatever was said last.
    QuitRequests(bool),
    /// The app's decision on a question it took from [`Handle::quit_requests`]: at most one
    /// for each, and none once the runtime has stopped. Its listener may take any time, so it
    /// can come after newer questions.
    QuitAnswer {
        /// The question it answers.
        request: dekto_core::QuitRequestId,
        /// True to quit; false to keep the app open, also when the listener failed.
        quit: bool,
    },
    /// Console text, with its original method.
    Console {
        /// Original console method.
        level: ConsoleLevel,
        /// Inspected argument text.
        text: String,
    },
    /// Uncaught task/job exception or unhandled rejection.
    Exception {
        /// The name of a thrown `Error`, such as `TypeError`; `None` for any other value
        /// and for an `Error` whose name is not a string.
        name: Option<String>,
        /// Exception message or inspected thrown value.
        message: String,
        /// Engine stack when available.
        stack: String,
        /// Whether this originated from a rejected promise.
        rejection: bool,
    },
    /// Initial script and its microtasks have completed.
    Ready,
    /// A script posted through [`Handle::refreshes`] and its microtasks have completed. It
    /// follows every batch the script committed and every exception that escaped either.
    /// Never sent once the runtime has stopped, so a script that stopped it has no answer.
    Refreshed {
        /// The [`Refresh::number`] of the script.
        number: u64,
        /// The script's completion value if that is a string of valid Unicode, cut at
        /// [`MAX_REFRESH_RESULT_BYTES`] on a character boundary; `None` for any other value
        /// and for a script that threw.
        result: Option<String>,
    },
    /// Final runtime notification, emitted once.
    Stopped(StopReason),
}

/// Owned native dialog command; its identity never enters the JS payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogCommand {
    /// Native session routing identity, the one [`DialogReply`] completes.
    pub id: dekto_core::files::DialogRequestId,
    /// Request that passed [`dekto_core::files::DialogRequest::validate`].
    pub request: dekto_core::files::DialogRequest,
}

/// Typed thread creation, transport and joining failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// OS thread creation failed.
    #[error("could not spawn JS thread: {0}")]
    Spawn(#[from] std::io::Error),
    /// An ordered event was refused and dropped; see the reason.
    #[error("native event queue is full: {reason}")]
    QueueFull {
        /// Which bound refused the event.
        reason: QueueFullReason,
    },
    /// A latest-value event was refused and dropped because a backstop cap was reached.
    /// Only a producer that posts for nodes it never retires can reach it.
    #[error("latest-value state is full: {resource}")]
    StateFull {
        /// Which cap was reached.
        resource: StateResource,
    },
    /// Runtime no longer receives messages.
    #[error("runtime is stopped")]
    Stopped,
    /// A stale or duplicate service completion.
    #[error(transparent)]
    AlertReply(#[from] dekto_core::AlertReplyError),
    /// Stale, duplicate, oversized or wrong-kind host service completion.
    #[error(transparent)]
    HostApiReply(#[from] dekto_core::HostApiReplyError),
    /// Unexpected Rust thread failure.
    #[error("JS thread failed")]
    Thread,
    /// Invalid resource configuration.
    #[error("resource limits must be positive and stack must not exceed 1 MiB")]
    Limits,
    /// Native startup must use the supported wire version.
    #[error("unsupported native startup version {0}")]
    StartupVersion(u32),
    /// Initial snapshot is invalid; app code has not run.
    #[error("invalid startup environment: {0}")]
    StartupEnvironment(#[from] dekto_core::EnvironmentError),
    /// A later native environment sample is invalid; the previous snapshot stays.
    #[error("invalid environment sample: {0}")]
    Environment(dekto_core::EnvironmentError),
}

/// Why an ordered event was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QueueFullReason {
    /// `Limits::message_capacity` ordered events are already queued.
    #[error("ordered capacity reached")]
    Capacity,
    /// Admitting the event would hold more than [`SEALED_STATE_BYTES`] of latest values in
    /// front of ordered events. Latest values keep coalescing, so no state is lost.
    #[error("sealed latest-value budget reached")]
    StateBudget,
}

/// Which latest-value backstop cap refused an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StateResource {
    /// [`MAX_TAIL_KEYS`] keys already hold a value after the newest ordered event.
    #[error("tail keys")]
    TailKeys,
    /// The value would hold more than [`MAX_TAIL_BYTES`] after the newest ordered event.
    #[error("tail bytes")]
    TailBytes,
}

#[cfg(test)]
mod tests;
