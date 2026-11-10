//! Dedicated JavaScript thread with engine-independent, owned native transport.
mod decode;
mod encode;
mod scheduler;
use scheduler::{Scheduler, Source};

mod diagnostics;
mod host;
mod log;
mod runtime;
mod session;
mod transport;
use diagnostics::{RejectionGuard, Rejections, checked, drain};
use host::{deliver, install};
use rquickjs::{Context, Ctx, Exception, Function, Object, Persistent, Runtime, Value};
use runtime::run;
use session::{Phase, Session};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tansy_core::{Acknowledgement, ApplyError, Batch, Event, Startup};
use transport::{Clock, Message};
pub use transport::{Handle, spawn};

/// Engine heap and execution-stack budgets, in bytes.
#[derive(Debug, Clone)]
pub struct Limits {
    /// `QuickJS` heap ceiling; host-side batches are governed by protocol budgets.
    pub memory_bytes: usize,
    /// Maximum engine stack usage, below the OS thread stack size.
    pub stack_bytes: usize,
    /// Maximum queued native messages. Delivery never waits for JS.
    pub message_capacity: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: 128 * 1024 * 1024,
            stack_bytes: 512 * 1024,
            message_capacity: 1024,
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
    Decode,
    /// Unsupported acknowledgement version.
    Version,
    /// Renderer rejected an owned batch.
    Apply,
    /// Engine or host installation failed.
    Engine,
}

/// Owned output delivered synchronously on the JS thread. The sink must return promptly.
#[derive(Debug)]
pub enum Output {
    /// Successful protocol acknowledgement.
    Acknowledged(Acknowledgement),
    /// Complete decoded commit; no partial batch is emitted.
    Batch(Batch),
    /// Console text, with its original method.
    Console {
        /// Original console method.
        level: ConsoleLevel,
        /// Inspected argument text.
        text: String,
    },
    /// Uncaught task/job exception or unhandled rejection.
    Exception {
        /// Exception message or inspected thrown value.
        message: String,
        /// Engine stack when available.
        stack: String,
        /// Whether this originated from a rejected promise.
        rejection: bool,
    },
    /// Initial script and its microtasks have completed.
    Ready,
    /// Final runtime notification, emitted once.
    Stopped(StopReason),
}

/// Typed thread creation, transport and joining failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// OS thread creation failed.
    #[error("could not spawn JS thread: {0}")]
    Spawn(#[from] std::io::Error),
    /// Native input queue reached its configured bound.
    #[error("native message queue is full")]
    QueueFull,
    /// Runtime no longer receives messages.
    #[error("runtime is stopped")]
    Stopped,
    /// Unexpected Rust thread failure.
    #[error("JS thread failed")]
    Thread,
    /// Invalid resource configuration.
    #[error("resource limits must be positive and stack must not exceed 1 MiB")]
    Limits,
    /// Native startup must use the supported wire version.
    #[error("unsupported native startup version {0}")]
    StartupVersion(u32),
}

#[cfg(test)]
mod tests;
#[cfg(test)]
use std::cell::Cell;
