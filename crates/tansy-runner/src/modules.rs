//! The native modules an app's runner registers, the worker threads that run their
//! calls (one per module, off the main and JS threads, for the whole process) and the one
//! target their events go to: the running session.
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    convert::Infallible,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    thread::JoinHandle,
    time::Duration,
};
use tansy_js::{Busy, CallParts, ModuleCall, ModuleEvents, ModuleHost, NativeModules};
use tansy_module::{
    Context, Emitter, Event, EventSink, MAX_QUEUED_CALLS, Module, PostError, RegistryError,
};

/// Stack of each module's worker thread, the size of a macOS main thread's. A module's
/// calls run on it, so it is what an ordinary Rust function gets, and a result at
/// `MAX_VALUE_DEPTH` drops in a few dozen frames of it. Dropping, cloning, comparing or
/// formatting a `Value` recurses to its full depth, so a module that builds a value nested
/// far deeper (tens of thousands of levels) can overflow this stack, which aborts the
/// process: that is the module's bug, and `catch_unwind` cannot catch it.
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

/// How long a quit waits for module workers to end before the process exits without
/// them: the time GPUI gives its own quit handlers. Only a module inside a call takes
/// any of it, since an idle worker ends as soon as it is told to.
pub(crate) const STOP_WAIT: Duration = Duration::from_millis(200);

/// The native modules a runner registers, in registration order, which is the order of
/// `__tansy.modules`.
#[derive(Default)]
pub struct Modules(Vec<Box<dyn Module>>);

impl Modules {
    /// No modules: the stock runner's registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// These modules and then `module`. Nothing is checked here: the runner checks the
    /// whole registry with [`tansy_module::check_registry`] before anything else, and an
    /// invalid one ends it with status 1 before any window opens.
    #[must_use]
    pub fn with(mut self, module: impl Module) -> Self {
        self.0.push(Box::new(module));
        self
    }
}

/// The modules' names and versions in registration order, as `hello` and
/// `--version --json` state them: a JSON object with one member per module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModuleVersions(Arc<[(&'static str, u32)]>);

// Its one user, the update trust, exists where the update store does.
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
impl ModuleVersions {
    /// Each module's name and version, in registration order; the names are distinct.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&'static str, u32)> {
        self.0.iter().copied()
    }
}

#[cfg(test)]
impl ModuleVersions {
    /// `modules`, whose names must be distinct, in this order.
    pub(crate) fn listing(modules: &[(&'static str, u32)]) -> Self {
        Self(modules.into())
    }
}

impl serde::Serialize for ModuleVersions {
    /// An object in registration order; the registry check made the names distinct.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, version) in self.0.iter() {
            map.serialize_entry(name, version)?;
        }
        map.end()
    }
}

/// A registry that [`tansy_module::check_registry`] accepted, whose workers have not
/// started.
pub(crate) struct Registered {
    /// Each module with the queue its worker takes calls from.
    modules: Vec<(Box<dyn Module>, Arc<Queue>)>,
    native: NativeModules,
    versions: ModuleVersions,
}

impl Registered {
    /// Checks `modules` as one registry; no thread starts here.
    ///
    /// # Errors
    /// The first problem [`tansy_module::check_registry`] finds.
    pub(crate) fn check(modules: Modules) -> Result<Self, RegistryError> {
        let modules: Vec<(Box<dyn Module>, Arc<Queue>)> = modules
            .0
            .into_iter()
            .map(|module| (module, Arc::new(Queue::new())))
            .collect();
        let routes = modules
            .iter()
            .map(|(module, queue)| (module.name(), queue.clone()))
            .collect();
        let native = NativeModules::new(
            modules.iter().map(|(module, _)| module.as_ref()),
            Arc::new(Routes(routes)),
        )?;
        let versions = ModuleVersions(
            modules
                .iter()
                .map(|(module, _)| (module.name(), module.version()))
                .collect(),
        );
        Ok(Self {
            modules,
            native,
            versions,
        })
    }

    pub(crate) fn versions(&self) -> &ModuleVersions {
        &self.versions
    }

    /// Starts one worker per module, named `tansy-module-<name>`, which a quit gives
    /// `wait` to end.
    ///
    /// # Errors
    /// The error of a thread that could not start; the workers started before it are
    /// stopped.
    pub(crate) fn start(self, wait: Duration) -> std::io::Result<Running> {
        let target = Arc::new(EventTarget::default());
        let (ending, ended) = mpsc::channel();
        let mut workers = Workers {
            queues: Vec::with_capacity(self.modules.len()),
            threads: Vec::with_capacity(self.modules.len()),
            ended,
        };
        for (module, queue) in self.modules {
            let name = format!("tansy-module-{}", module.name());
            workers.queues.push(queue.clone());
            let ending = ending.clone();
            let context = Context::new(Emitter::new(module.name(), target.clone()));
            let started = std::thread::Builder::new()
                .name(name)
                .stack_size(WORKER_STACK_BYTES)
                .spawn(move || work(module, &queue, &context, ending));
            match started {
                Ok(thread) => workers.threads.push(thread),
                Err(error) => {
                    workers.stop(Duration::ZERO);
                    return Err(error);
                }
            }
        }
        Ok(Running {
            native: self.native,
            workers: RefCell::new(Some(workers)),
            wait,
            target,
        })
    }
}

/// The process's native modules: what every session's JS calls, and the workers that run
/// those calls until the process quits. Main thread only.
pub(crate) struct Running {
    native: NativeModules,
    /// `None` once stopped, and for a process without modules.
    workers: RefCell<Option<Workers>>,
    /// What [`Running::stop`] gives the workers.
    wait: Duration,
    /// Where every module's emitter sends its events.
    target: Arc<EventTarget>,
}

impl Running {
    /// No modules and no workers.
    pub(crate) fn none() -> Self {
        Self {
            native: NativeModules::default(),
            workers: RefCell::new(None),
            wait: Duration::ZERO,
            target: Arc::default(),
        }
    }

    /// Sends every module's later events to `events`, a session's whose JS runs, or with
    /// `None` refuses them as no session. An emit that returned before this call went to
    /// the previous target; one that starts after it goes to the new one.
    pub(crate) fn route(&self, events: Option<ModuleEvents>) {
        self.target.route(events);
    }

    /// An emitter of `module` into the same target as the modules' own.
    #[cfg(test)]
    pub(crate) fn emitter(&self, module: &'static str) -> Emitter {
        Emitter::new(module, self.target.clone())
    }

    /// The registry and host one session's JS calls through; every session shares them.
    pub(crate) fn native(&self) -> NativeModules {
        self.native.clone()
    }

    /// Stops the workers, the first time: calls not yet taken are dropped, which rejects
    /// them `module_crashed` (for a session that has ended, nothing), and every later call
    /// is refused `busy`. Waits for the workers to end, at most for the stop wait; one
    /// still inside a module's call is left to end with the process. Returns what became of
    /// them; `None` if they were already stopped, or there were none.
    pub(crate) fn stop(&self) -> Option<Stopped> {
        let workers = self.workers.borrow_mut().take()?;
        Some(workers.stop(self.wait))
    }
}

/// What a stop did with the workers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stopped {
    /// Workers that ended within the wait and were joined.
    pub(crate) joined: usize,
    /// Workers still inside a call when the wait ran out.
    pub(crate) detached: usize,
}

/// The running workers.
struct Workers {
    queues: Vec<Arc<Queue>>,
    threads: Vec<JoinHandle<()>>,
    /// Disconnected once every worker has ended: each holds a sender until its last
    /// statement, and nothing is ever sent.
    ended: mpsc::Receiver<Infallible>,
}

impl Workers {
    fn stop(self, wait: Duration) -> Stopped {
        for queue in &self.queues {
            queue.close();
        }
        // One wait for all: it ends early once the last worker has ended.
        let _ = self.ended.recv_timeout(wait);
        let mut stopped = Stopped {
            joined: 0,
            detached: 0,
        };
        for thread in self.threads {
            if thread.is_finished() {
                // A worker's panic outside a call has nothing left to report to.
                let _ = thread.join();
                stopped.joined += 1;
            } else {
                stopped.detached += 1;
            }
        }
        stopped
    }
}

/// Runs `module`'s calls from `queue`, one at a time and each with `context`, until the
/// queue is closed.
fn work(
    mut module: Box<dyn Module>,
    queue: &Queue,
    context: &Context,
    ending: mpsc::Sender<Infallible>,
) {
    // After a panic the module's state is unknown, so it takes no more calls.
    let mut crashed = false;
    while let Some(call) = queue.next() {
        let CallParts {
            function,
            arguments,
            reply,
            ..
        } = call.into_parts();
        if crashed {
            reply.crashed();
            continue;
        }
        match catch_unwind(AssertUnwindSafe(|| {
            module.call(function, arguments, context)
        })) {
            Ok(result) => reply.complete(result),
            Err(payload) => {
                crashed = true;
                reply.crashed();
                // A payload whose own drop panicked would end this worker with calls
                // queued behind it. A module crashes once, so this leaks one box at most.
                std::mem::forget(payload);
            }
        }
    }
    if let Err(payload) = catch_unwind(AssertUnwindSafe(move || drop(module))) {
        std::mem::forget(payload);
    }
    drop(ending);
}

/// The session every module's events go to: the one whose JS runs, if any. Every emitter
/// of the process shares it, so an emitter a module keeps follows each replacement.
#[derive(Default)]
struct EventTarget(Mutex<Option<ModuleEvents>>);

impl EventTarget {
    fn route(&self, events: Option<ModuleEvents>) {
        let replaced = std::mem::replace(&mut *self.lock(), events);
        drop(replaced);
    }

    /// The only critical sections replace the target or post one event through it, so a
    /// panic elsewhere while the lock was held cannot leave it half written.
    fn lock(&self) -> MutexGuard<'_, Option<ModuleEvents>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl EventSink for EventTarget {
    /// Never waits for JS or the main thread: the target's lock is held while the session's
    /// queue takes the event, which holds its own lock only to push it.
    fn post(&self, event: Event) -> Result<(), PostError> {
        match &*self.lock() {
            Some(events) => events.post(event),
            None => Err(PostError::NoSession),
        }
    }
}

/// Where each module's calls go: its own queue.
struct Routes(HashMap<&'static str, Arc<Queue>>);

impl ModuleHost for Routes {
    /// Never waits: the queue's lock is held only to push or pop one call.
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        let Some(queue) = self.0.get(call.module()) else {
            unreachable!("JS submits only calls to the modules this host was built with")
        };
        queue.offer(call)
    }
}

/// The calls waiting for one module's worker, at most [`MAX_QUEUED_CALLS`] of them.
///
/// Its own queue rather than a channel, because closing it must reach the worker while
/// every session's `NativeModules`, so a sender, may still be held by a JS thread that
/// never ends.
struct Queue {
    state: Mutex<QueueState>,
    /// Signalled when a call is queued or the queue closes.
    ready: Condvar,
}

struct QueueState {
    calls: VecDeque<ModuleCall>,
    /// The process is quitting: no call is taken or run any more.
    closed: bool,
}

impl Queue {
    fn new() -> Self {
        Self {
            state: Mutex::new(QueueState {
                calls: VecDeque::with_capacity(MAX_QUEUED_CALLS),
                closed: false,
            }),
            ready: Condvar::new(),
        }
    }

    /// Queues `call` if the queue is open and has room; otherwise hands it back.
    fn offer(&self, call: ModuleCall) -> Result<(), Busy> {
        let mut state = self.lock();
        if state.closed || state.calls.len() >= MAX_QUEUED_CALLS {
            return Err(Busy(call));
        }
        state.calls.push_back(call);
        drop(state);
        self.ready.notify_one();
        Ok(())
    }

    /// The oldest call, waiting for one; `None` once the queue is closed.
    fn next(&self) -> Option<ModuleCall> {
        let state = self.lock();
        let mut state = self
            .ready
            .wait_while(state, |state| state.calls.is_empty() && !state.closed)
            .unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return None;
        }
        debug_assert!(
            !state.calls.is_empty(),
            "the wait ends with a call or closed"
        );
        state.calls.pop_front()
    }

    /// Closes the queue and drops the calls in it, outside the lock: their replies
    /// complete as `module_crashed`, which never waits for JS.
    fn close(&self) {
        let dropped = {
            let mut state = self.lock();
            state.closed = true;
            std::mem::take(&mut state.calls)
        };
        self.ready.notify_all();
        drop(dropped);
    }

    /// Every critical section is one queue operation or a flag write, so a panic elsewhere
    /// while the lock was held cannot leave the state half written.
    fn lock(&self) -> MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
