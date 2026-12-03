//! Events: values a module pushes to JavaScript on its own, during a call or later, from
//! any thread, through an [`Emitter`] it takes from its call's [`Context`].

use std::fmt;
use std::sync::Arc;

use thiserror::Error;

use crate::budget::{Budget, LimitError};
use crate::names::{NameError, validate_name};
use crate::value::Value;

/// What a module's [`call`](crate::Module::call) is given besides its arguments.
///
/// The host builds one for each module; a module author's own unit tests build one with
/// [`Context::new`] around an [`Emitter`] whose [`EventSink`] the test supplies.
#[derive(Clone, Debug)]
pub struct Context {
    emitter: Emitter,
}

impl Context {
    /// The context whose [`emitter`](Self::emitter) is `emitter`.
    #[must_use]
    pub fn new(emitter: Emitter) -> Self {
        Self { emitter }
    }

    /// The module's emitter. The clone stays usable after the call returns, from any
    /// thread, for as long as the module keeps it.
    #[must_use]
    pub fn emitter(&self) -> Emitter {
        self.emitter.clone()
    }
}

/// Sends one module's events to JavaScript.
///
/// Every clone sends as the same module, to the same [`EventSink`]. [`emit`](Self::emit)
/// never blocks: it checks the event on the calling thread and hands it on, and the sink
/// holds a lock at most while it queues the event.
#[derive(Clone)]
pub struct Emitter {
    module: &'static str,
    sink: Arc<dyn EventSink>,
}

impl Emitter {
    /// The emitter of `module`, whose events go to `sink`. The host passes the module's
    /// registered name; nothing checks it here.
    #[must_use]
    pub fn new(module: &'static str, sink: Arc<dyn EventSink>) -> Self {
        Self { module, sink }
    }

    /// The name of the module this emitter sends as.
    #[must_use]
    pub fn module(&self) -> &'static str {
        self.module
    }

    /// Sends `value` as the event `event`.
    ///
    /// The name and the value are checked first, on the calling thread, so a refused
    /// event never reaches the sink. Never blocks.
    ///
    /// # Errors
    ///
    /// In this order: [`EmitError::InvalidName`] when `event` breaks
    /// [`validate_name`]; [`EmitError::TooLarge`] when `value` breaks
    /// [`Budget::event`]; then what the sink refuses, [`EmitError::Full`] or
    /// [`EmitError::NoSession`]. A refused event is dropped.
    pub fn emit(&self, event: &str, value: Value) -> Result<(), EmitError> {
        validate_name(event).map_err(EmitError::InvalidName)?;
        let mut budget = Budget::event();
        value.check(&mut budget).map_err(EmitError::TooLarge)?;
        let event = Event {
            module: self.module,
            name: event.to_owned(),
            bytes: budget.bytes() + event.len(),
            value,
        };
        self.sink.post(event).map_err(EmitError::from)
    }
}

impl fmt::Debug for Emitter {
    /// Shows the module's name only.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Emitter")
            .field("module", &self.module)
            .finish_non_exhaustive()
    }
}

/// Where an [`Emitter`]'s events go: the host's queue for the JavaScript session that
/// receives them.
///
/// [`post`](Self::post) is called on the emitting thread, any thread, and must not block:
/// it may take a lock only to queue the event.
pub trait EventSink: Send + Sync {
    /// Queues `event` for JavaScript.
    ///
    /// # Errors
    ///
    /// [`PostError::Full`] when the queue's caps leave no room for it, or
    /// [`PostError::NoSession`] when no session receives events now. The event is
    /// dropped then.
    fn post(&self, event: Event) -> Result<(), PostError>;
}

/// One event an [`Emitter`] checked: its name follows [`validate_name`] and its value is
/// within [`Budget::event`]. Only an emitter makes one.
pub struct Event {
    module: &'static str,
    name: String,
    value: Value,
    bytes: usize,
}

impl Event {
    /// The name of the module that sent it.
    #[must_use]
    pub fn module(&self) -> &'static str {
        self.module
    }

    /// The event's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The event's value.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// What the event costs a queue: the bytes [`Budget::event`] charged its value
    /// (string, byte and key bytes) plus the bytes of its name. The module's name is not
    /// counted: it is static, never copied.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

impl fmt::Debug for Event {
    /// Shows the names and the cost, never the value.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Event")
            .field("module", &self.module)
            .field("name", &self.name)
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

/// Why an [`EventSink`] refused an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PostError {
    /// The receiving session's queue holds
    /// [`MAX_QUEUED_EVENTS`](crate::MAX_QUEUED_EVENTS) events, or the event would take
    /// it past [`MAX_QUEUED_EVENT_BYTES`](crate::MAX_QUEUED_EVENT_BYTES).
    #[error("the session's event queue is full")]
    Full,
    /// No session receives events now.
    #[error("no session receives events")]
    NoSession,
}

/// Why [`Emitter::emit`] did not send an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EmitError {
    /// The event's name breaks [`validate_name`].
    #[error("event name is invalid: {0}")]
    InvalidName(NameError),
    /// The event's value breaks [`Budget::event`].
    #[error("event value is too large: {0}")]
    TooLarge(LimitError),
    /// The receiving session's queue is full: it holds
    /// [`MAX_QUEUED_EVENTS`](crate::MAX_QUEUED_EVENTS) events, or the event would take
    /// it past [`MAX_QUEUED_EVENT_BYTES`](crate::MAX_QUEUED_EVENT_BYTES). JavaScript
    /// has not taken the events before it yet.
    #[error("the session's event queue is full")]
    Full,
    /// No session receives events now: none has started, one is being replaced, the app
    /// is quitting, or the receiving session's JavaScript has stopped.
    #[error("no session receives events")]
    NoSession,
}

impl From<PostError> for EmitError {
    fn from(error: PostError) -> Self {
        match error {
            PostError::Full => Self::Full,
            PostError::NoSession => Self::NoSession,
        }
    }
}
