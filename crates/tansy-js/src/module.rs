//! Native module calls and events (host interface 5): the registry JS reads as
//! `__tansy.modules`, the [`ModuleHost`] a call leaves the JS thread through, the
//! [`ModuleReply`] that brings its result back, and the [`ModuleEvents`] endpoint a
//! module's events reach a session through.
//!
//! Everything here is engine-neutral owned data: a call carries tansy-module
//! [`Arguments`] and a reply endpoint that any thread can complete, and an event is a
//! checked [`Event`]. Promise resolvers stay on the JS thread, keyed by the call's token,
//! and never cross threads.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc::SyncSender};

use tansy_module::{
    Arguments, Budget, Event, EventSink, MAX_QUEUED_EVENT_BYTES, MAX_QUEUED_EVENTS, Module,
    ModuleError, PostError, RegistryError, Value, check_registry,
};

use super::Message;

/// The native modules one session's JS can call, and where their calls go.
///
/// The only constructors are [`NativeModules::default`], which registers nothing (so
/// `__tansy.modules` is empty and every call is `no_module`), and [`NativeModules::new`],
/// which checks the registry with [`check_registry`]. A registry that breaks a name rule
/// therefore never reaches a session. Clones share one registry and its hosts.
#[derive(Clone, Default)]
pub struct NativeModules(Option<Arc<Registry>>);

struct Registry {
    /// In registration order, which is the order of `__tansy.modules`.
    modules: Vec<Entry>,
    /// Each module's position in `modules`.
    positions: HashMap<&'static str, usize>,
}

struct Entry {
    name: &'static str,
    version: u32,
    functions: &'static [&'static str],
    lookup: HashSet<&'static str>,
    /// Where this module's calls go, and only this module's.
    host: Arc<dyn ModuleHost>,
}

/// One registered module as JS reads it: its name, version and functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) name: &'static str,
    pub(crate) version: u32,
    pub(crate) functions: &'static [&'static str],
}

/// A registered module and function, and the host registered with that module.
pub(crate) struct Found<'registry> {
    pub(crate) module: &'static str,
    pub(crate) function: &'static str,
    pub(crate) host: &'registry Arc<dyn ModuleHost>,
}

impl NativeModules {
    /// The modules of `modules`, in that order, each with the host its calls are
    /// submitted to. A host receives only the calls of the module it is paired with, so
    /// it never has to look a call's module up. Names, versions and function lists are
    /// read once, here.
    ///
    /// # Errors
    ///
    /// The [`RegistryError`] [`check_registry`] returns: too many modules, a name that
    /// breaks the name rule, or a module or function listed twice.
    pub fn new<'module>(
        modules: impl IntoIterator<Item = (&'module dyn Module, Arc<dyn ModuleHost>)>,
    ) -> Result<Self, RegistryError> {
        let modules: Vec<(&dyn Module, Arc<dyn ModuleHost>)> = modules.into_iter().collect();
        check_registry(modules.iter().map(|(module, _)| *module))?;
        if modules.is_empty() {
            return Ok(Self::default());
        }
        let entries: Vec<Entry> = modules
            .into_iter()
            .map(|(module, host)| Entry {
                name: module.name(),
                version: module.version(),
                functions: module.functions(),
                lookup: module.functions().iter().copied().collect(),
                host,
            })
            .collect();
        let positions = entries
            .iter()
            .enumerate()
            .map(|(position, entry)| (entry.name, position))
            .collect();
        Ok(Self(Some(Arc::new(Registry {
            modules: entries,
            positions,
        }))))
    }

    /// The registered modules, in registration order.
    pub(crate) fn listed(&self) -> impl Iterator<Item = Listed> + '_ {
        self.0.iter().flat_map(|registry| {
            registry.modules.iter().map(|entry| Listed {
                name: entry.name,
                version: entry.version,
                functions: entry.functions,
            })
        })
    }

    /// The registered names of `module` and its `function`, and the host registered with
    /// that module, or `None` when the runner has no such module or the module no such
    /// function.
    pub(crate) fn find(&self, module: &str, function: &str) -> Option<Found<'_>> {
        let registry = self.0.as_ref()?;
        let entry = registry.modules.get(*registry.positions.get(module)?)?;
        let function = entry.lookup.get(function)?;
        Some(Found {
            module: entry.name,
            function,
            host: &entry.host,
        })
    }
}

impl fmt::Debug for NativeModules {
    /// Lists each module's name and version; the host is not shown.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_map()
            .entries(self.listed().map(|module| (module.name, module.version)))
            .finish()
    }
}

/// Where one registered module's calls go: native code, usually a bounded queue with a
/// worker thread behind it. [`NativeModules::new`] pairs each module with its host, and
/// a host receives only that module's calls.
///
/// The JS thread calls [`submit`](Self::submit) while JS waits, so it must return at once:
/// it may hand the call to a queue that has room, and must never block on a full one.
pub trait ModuleHost: Send + Sync {
    /// Takes `call`, a call of the module this host is registered with, for that module's
    /// worker. The worker completes the call's reply from any thread, once; a reply
    /// dropped without completion completes as `module_crashed`.
    ///
    /// # Errors
    ///
    /// [`Busy`] holding `call` itself, unchanged, when the module cannot take another call
    /// now; JS then rejects the call `busy` and its reply is never delivered.
    fn submit(&self, call: ModuleCall) -> Result<(), Busy>;
}

/// The call a [`ModuleHost`] refused because its module is full, handed back unchanged.
#[derive(Debug)]
pub struct Busy(pub ModuleCall);

/// One call from JS: the registered module and function it names, its decoded arguments
/// (already held to [`Budget::call`]) and the endpoint its result goes to.
pub struct ModuleCall {
    module: &'static str,
    function: &'static str,
    arguments: Arguments,
    reply: ModuleReply,
}

/// The parts of a [`ModuleCall`], for the worker that runs it.
#[derive(Debug)]
pub struct CallParts {
    /// The registered module's name.
    pub module: &'static str,
    /// The registered function's name.
    pub function: &'static str,
    /// The arguments, within [`Budget::call`].
    pub arguments: Arguments,
    /// Where the result goes.
    pub reply: ModuleReply,
}

impl ModuleCall {
    pub(crate) fn new(
        module: &'static str,
        function: &'static str,
        arguments: Arguments,
        reply: ModuleReply,
    ) -> Self {
        Self {
            module,
            function,
            arguments,
            reply,
        }
    }

    /// The registered module's name: always the module the receiving host is registered
    /// with.
    #[must_use]
    pub fn module(&self) -> &'static str {
        self.module
    }

    /// The registered function's name.
    #[must_use]
    pub fn function(&self) -> &'static str {
        self.function
    }

    /// The arguments, within [`Budget::call`].
    #[must_use]
    pub fn arguments(&self) -> &Arguments {
        &self.arguments
    }

    /// Takes the call apart for the worker that runs it.
    #[must_use]
    pub fn into_parts(self) -> CallParts {
        CallParts {
            module: self.module,
            function: self.function,
            arguments: self.arguments,
            reply: self.reply,
        }
    }

    /// The reply, for the JS thread to disarm when the host hands the call back.
    pub(crate) fn into_reply(self) -> ModuleReply {
        self.reply
    }
}

impl fmt::Debug for ModuleCall {
    /// Shows the names and the argument count, never the arguments themselves.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModuleCall")
            .field("module", &self.module)
            .field("function", &self.function)
            .field("arguments", &self.arguments.len())
            .finish_non_exhaustive()
    }
}

/// A call's token, unique within its session and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CallId(u64);

impl CallId {
    pub(crate) const FIRST: Self = Self(1);

    /// The next token, or `None` once tokens cannot advance without wrapping.
    pub(crate) fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

/// What a completed call hands JS.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// The module's result, within [`Budget::result`].
    Value(Value),
    /// The module's own error: `module_failed`.
    Failed(ModuleError),
    /// The module panicked, or the reply was dropped without completion: `module_crashed`.
    Crashed,
    /// The result broke [`Budget::result`]: `too_large`.
    TooLarge,
}

/// The completion endpoint of one call. Completing it never waits for JS: the result
/// waits in its session's queue until JS takes it in a later native turn.
///
/// It completes exactly once: [`complete`](Self::complete) and [`crashed`](Self::crashed)
/// take it by value, and dropping it uncompleted completes it as `module_crashed`, so no
/// call stays pending in JS because its endpoint was lost. A completion for a session that
/// has ended is dropped.
pub struct ModuleReply {
    lane: Arc<Lane>,
    id: CallId,
    /// False once completed or disarmed, so `Drop` posts nothing.
    armed: bool,
}

impl ModuleReply {
    pub(crate) fn new(lane: Arc<Lane>, id: CallId) -> Self {
        Self {
            lane,
            id,
            armed: true,
        }
    }

    /// Completes the call with the module's result. A value over [`Budget::result`] is
    /// refused here, on the calling thread, and JS receives `too_large` instead; an
    /// `Err` reaches JS as `module_failed` with the error's code as `reason`.
    pub fn complete(mut self, result: Result<Value, ModuleError>) {
        let outcome = match result {
            Ok(value) if value.check(&mut Budget::result()).is_ok() => Outcome::Value(value),
            Ok(_) => Outcome::TooLarge,
            Err(error) => Outcome::Failed(error),
        };
        self.finish(outcome);
    }

    /// Completes the call as `module_crashed`: the module panicked in this call or an
    /// earlier one.
    pub fn crashed(mut self) {
        self.finish(Outcome::Crashed);
    }

    /// Drops the endpoint without completing it, for a call JS no longer waits for.
    pub(crate) fn disarm(mut self) {
        self.armed = false;
    }

    fn finish(&mut self, outcome: Outcome) {
        self.armed = false;
        self.lane.complete(self.id, outcome);
    }
}

impl Drop for ModuleReply {
    fn drop(&mut self) {
        if self.armed {
            self.finish(Outcome::Crashed);
        }
    }
}

impl fmt::Debug for ModuleReply {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModuleReply")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Where native modules' events reach one session: its queue, shared with the session's
/// call completions. Clones share the queue.
///
/// [`post`](EventSink::post) never waits for JS: it holds the queue's lock only to check
/// the caps and push the event, then wakes JS, which delivers the event in a later native
/// turn. A post fails [`PostError::NoSession`] once the session's runtime has stopped (a
/// fatal, a shutdown, or the end of its run) and [`PostError::Full`] while the session
/// holds [`MAX_QUEUED_EVENTS`] events, or the event would take the
/// [`Event::bytes`] of those it holds past [`MAX_QUEUED_EVENT_BYTES`].
#[derive(Clone)]
pub struct ModuleEvents(pub(crate) Arc<Lane>);

impl EventSink for ModuleEvents {
    fn post(&self, event: Event) -> Result<(), PostError> {
        self.0.post_event(event)
    }
}

impl fmt::Debug for ModuleEvents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModuleEvents")
            .finish_non_exhaustive()
    }
}

/// One entry of a session's module queue, as JS takes it.
#[derive(Debug)]
pub(crate) enum Delivery {
    /// The call `CallId` completed with `Outcome`.
    Completion(CallId, Outcome),
    /// A module emitted this event.
    Event(Event),
}

/// One session's module queue: call completions and events, in the order they were
/// posted, until JS takes them.
///
/// Completions are bounded by the calls in flight: each admitted call has one reply,
/// which completes at most once, and JS admits at most
/// [`MAX_PENDING_CALLS`](tansy_module::MAX_PENDING_CALLS) at a time. Events are bounded by
/// [`MAX_QUEUED_EVENTS`] and [`MAX_QUEUED_EVENT_BYTES`], which never refuse a completion.
#[derive(Default)]
pub(crate) struct Lane(Mutex<LaneState>);

#[derive(Default)]
struct LaneState {
    ready: VecDeque<Delivery>,
    /// The events in `ready`, at most [`MAX_QUEUED_EVENTS`].
    events: usize,
    /// The sum of their [`Event::bytes`], at most [`MAX_QUEUED_EVENT_BYTES`].
    event_bytes: usize,
    /// The session ended: completions and events are dropped.
    closed: bool,
    /// Wakes the runtime the lane belongs to, once it is spawned.
    wake: Option<SyncSender<Message>>,
}

impl Lane {
    /// Lets later completions and events wake the runtime behind `wake`.
    pub(crate) fn connect(&self, wake: &SyncSender<Message>) {
        let mut state = self.lock();
        if !state.closed {
            state.wake = Some(wake.clone());
        }
    }

    fn complete(&self, id: CallId, outcome: Outcome) {
        let (wake, dropped) = {
            let mut state = self.lock();
            if state.closed {
                (None, Some(outcome))
            } else {
                state.ready.push_back(Delivery::Completion(id, outcome));
                (state.wake.clone(), None)
            }
        };
        // A refused result may be large; free it after the lock is released.
        drop(dropped);
        Self::wake(wake);
    }

    fn post_event(&self, event: Event) -> Result<(), PostError> {
        let (wake, refused) = {
            let mut state = self.lock();
            if state.closed {
                (None, Some((event, PostError::NoSession)))
            } else if state.events == MAX_QUEUED_EVENTS
                // `event_bytes` never passes the cap: it grows only by at most what is left.
                || event.bytes() > MAX_QUEUED_EVENT_BYTES - state.event_bytes
            {
                (None, Some((event, PostError::Full)))
            } else {
                state.events += 1;
                state.event_bytes += event.bytes();
                state.ready.push_back(Delivery::Event(event));
                (state.wake.clone(), None)
            }
        };
        Self::wake(wake);
        // A refused value may be large; free it after the lock is released.
        match refused {
            None => Ok(()),
            Some((event, error)) => {
                drop(event);
                Err(error)
            }
        }
    }

    fn wake(wake: Option<SyncSender<Message>>) {
        if let Some(wake) = wake {
            // Full means a wake is already pending, and JS looks at the lane again.
            let _ = wake.try_send(Message::Wake);
        }
    }

    /// The oldest completion or event JS has not taken.
    pub(crate) fn take(&self) -> Option<Delivery> {
        let mut state = self.lock();
        let taken = state.ready.pop_front();
        if let Some(Delivery::Event(event)) = &taken {
            debug_assert!(state.events > 0 && state.event_bytes >= event.bytes());
            state.events -= 1;
            state.event_bytes -= event.bytes();
        }
        taken
    }

    pub(crate) fn ready(&self) -> bool {
        !self.lock().ready.is_empty()
    }

    /// Ends the session's lane: what waits is dropped, and so is every later completion
    /// and event.
    pub(crate) fn close(&self) {
        let ready = {
            let mut state = self.lock();
            state.closed = true;
            state.wake = None;
            state.events = 0;
            state.event_bytes = 0;
            std::mem::take(&mut state.ready)
        };
        drop(ready);
    }

    /// Every critical section is one queue operation with its counts, or a flag write, so
    /// a panic elsewhere while the lock was held cannot leave the state half written.
    fn lock(&self) -> MutexGuard<'_, LaneState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
pub(crate) mod tests;
