use super::{
    ApplyError, Arc, AtomicBool, Clock, Context, Ctx, Function, Message, Options, Ordering, Output,
    Rc, Receiver, RefCell, RejectionGuard, Rejections, Reserve, ReserveGuard, Runtime, Scheduler,
    Session, Source, StopReason, Watchdog, checked, decode, deliver, drain, encode, heap_probe,
    install,
};
use crate::module::Delivery;
use std::num::NonZeroUsize;

#[derive(Debug, thiserror::Error)]
pub(super) enum RunError {
    #[error(transparent)]
    Engine(#[from] rquickjs::Error),
    #[error(transparent)]
    Transport(#[from] super::Error),
}

struct ServiceGuard<'session>(&'session Session);

impl Drop for ServiceGuard<'_> {
    fn drop(&mut self) {
        self.0.clear_services();
    }
}

/// Closes the environment, update status, module, HTTP, socket, notification and file lanes and the
/// refresh and quit slots however the run ends.
struct DeliveryGuard<'run>(&'run super::transport::Inbox);

impl Drop for DeliveryGuard<'_> {
    fn drop(&mut self) {
        self.0.close_deliveries();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeSource {
    Alert,
    Clipboard,
    Link,
    Dialog,
    Quit,
    Environment,
    Updates,
    Module,
    NotificationReply,
    NotificationResponse,
    Files,
    Http,
    Socket,
    Refresh,
    Event,
}

impl NativeSource {
    /// How many sources the rotation visits: one turn looks at each at most once.
    const COUNT: usize = 15;

    fn next(self) -> Self {
        match self {
            Self::Alert => Self::Clipboard,
            Self::Clipboard => Self::Link,
            Self::Link => Self::Dialog,
            Self::Dialog => Self::Quit,
            Self::Quit => Self::Environment,
            Self::Environment => Self::Updates,
            Self::Updates => Self::Module,
            Self::Module => Self::NotificationReply,
            Self::NotificationReply => Self::NotificationResponse,
            Self::NotificationResponse => Self::Files,
            Self::Files => Self::Http,
            Self::Http => Self::Socket,
            Self::Socket => Self::Refresh,
            Self::Refresh => Self::Event,
            Self::Event => Self::Alert,
        }
    }

    fn deliver(
        &mut self,
        entries: &Entries<'_>,
        inbox: &super::transport::Inbox,
        control: &super::host::Control,
    ) -> Result<bool, super::Error> {
        let mut worked = false;
        for _ in 0..Self::COUNT {
            if entries.state.stopped() {
                break;
            }
            let candidate = *self;
            *self = self.next();
            match candidate {
                NativeSource::Alert => {
                    if let Some(result) = inbox.alerts.take()? {
                        worked = true;
                        entries.turn(|ctx| entries.state.complete_alert(ctx, result));
                    }
                }
                NativeSource::Clipboard => {
                    if let Some(result) = inbox.clipboard.take()? {
                        worked = true;
                        entries.turn(|ctx| entries.state.complete_clipboard(ctx, result));
                    }
                }
                NativeSource::Link => {
                    if let Some(result) = inbox.linking.take()? {
                        worked = true;
                        entries.turn(|ctx| entries.state.complete_link(ctx, result));
                    }
                }
                NativeSource::Dialog => {
                    if let Some(result) = inbox.dialog.take()? {
                        worked = true;
                        entries.turn(|ctx| entries.state.complete_dialog(ctx, result));
                    }
                }
                NativeSource::Quit => worked = quit_question(entries, inbox, control)?,
                NativeSource::Environment => {
                    if let Some(snapshot) = inbox.environment.take()? {
                        worked = true;
                        entries.turn(|ctx| {
                            deliver(
                                ctx,
                                control,
                                "environment",
                                super::host::environment(ctx, &snapshot),
                            )
                        });
                    }
                }
                NativeSource::Updates => {
                    if let Some(status) = inbox.updates.take() {
                        worked = true;
                        entries.turn(|ctx| {
                            deliver(ctx, control, "updates", super::host::updates(ctx, &status))
                        });
                    }
                }
                NativeSource::Module => {
                    if let Some(delivery) = inbox.modules.take() {
                        worked = true;
                        match delivery {
                            Delivery::Completion(id, outcome) => {
                                entries.turn(|ctx| entries.state.complete_module(ctx, id, outcome));
                            }
                            Delivery::Event(event) => {
                                entries.turn(|ctx| {
                                    let data = super::session::module_event(ctx, &event);
                                    deliver(ctx, control, "module", data)
                                });
                            }
                        }
                    }
                }
                NativeSource::NotificationReply => worked = notification_reply(entries, inbox),
                NativeSource::NotificationResponse => {
                    worked = notification_response(entries, inbox, control);
                }
                NativeSource::Files => worked = file_reply(entries, inbox),
                NativeSource::Http => {
                    if inbox.http.ready() {
                        worked = true;
                        entries.turn(|ctx| entries.state.deliver_http(ctx));
                    }
                }
                NativeSource::Socket => worked = socket_event(entries, inbox),
                NativeSource::Refresh => worked = refresh(entries, inbox),
                NativeSource::Event => {
                    if let Some(event) = inbox.pop()? {
                        worked = true;
                        entries
                            .turn(|ctx| deliver(ctx, control, "event", encode::event(ctx, &event)));
                    }
                }
            }
            if worked {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Settles the oldest notification reply JS has not taken; false when none waits.
fn notification_reply(entries: &Entries<'_>, inbox: &super::transport::Inbox) -> bool {
    let Some(completion) = inbox.notification_replies.take() else {
        return false;
    };
    entries.turn(|ctx| entries.state.complete_notification(ctx, completion));
    true
}

/// Settles the oldest file call completion JS has not taken; false when none waits.
fn file_reply(entries: &Entries<'_>, inbox: &super::transport::Inbox) -> bool {
    let Some(completion) = inbox.files.take() else {
        return false;
    };
    entries.turn(|ctx| entries.state.complete_file(ctx, completion));
    true
}

/// Delivers the oldest socket event JS has not taken; false when none waits.
fn socket_event(entries: &Entries<'_>, inbox: &super::transport::Inbox) -> bool {
    let Some(arrival) = inbox.sockets.take() else {
        return false;
    };
    entries.turn(|ctx| entries.state.deliver_socket(ctx, arrival));
    true
}

/// Hands the waiting quit question to the app's listener; false when none waits, or when the
/// result of an alert or of an open or save panel does.
///
/// Native ends the sheet that is up before it asks, and the listener may want to show one of
/// its own, which is refused while the old one's result is still on its way. Seeing the
/// question first is what makes that hold: a result native completed before it asked is then
/// visible to the checks that follow.
fn quit_question(
    entries: &Entries<'_>,
    inbox: &super::transport::Inbox,
    control: &super::host::Control,
) -> Result<bool, super::Error> {
    let Some(request) = inbox.quits.waiting() else {
        return Ok(false);
    };
    if inbox.alerts.ready()? || inbox.dialog.ready()? || !inbox.quits.take(request) {
        return Ok(false);
    }
    entries.turn(|ctx| {
        let answer =
            super::session::quit::answer(ctx, entries.state.clone(), entries.sink.clone(), request);
        deliver(ctx, control, "quit", answer.map(Function::into_value))
    });
    Ok(true)
}

/// Evaluates the waiting refresh script and answers it; false when none waits.
fn refresh(entries: &Entries<'_>, inbox: &super::transport::Inbox) -> bool {
    let Some(refresh) = inbox.refreshes.take() else {
        return false;
    };
    let number = refresh.number;
    let mut result = None;
    entries.turn(|ctx| {
        result = crate::refresh::evaluate(ctx, refresh)?;
        Ok(())
    });
    // The answer waits for the microtasks, as `Ready` does for the bundle's, so that what
    // escapes them is reported before it.
    entries.drain();
    if !entries.state.stopped() && !entries.shutdown.load(Ordering::Acquire) {
        (entries.sink)(Output::Refreshed { number, result });
    }
    true
}

/// Hands the oldest notification click JS has not taken to the listener; false when none
/// waits.
fn notification_response(
    entries: &Entries<'_>,
    inbox: &super::transport::Inbox,
    control: &super::host::Control,
) -> bool {
    let Some(response) = inbox.notification_responses.take() else {
        return false;
    };
    entries.turn(|ctx| {
        let data = super::session::notifications::response_value(ctx, response);
        deliver(ctx, control, "notification", data)
    });
    true
}

pub(super) fn run(
    options: Options,
    receiver: &Receiver<Message>,
    shutdown: &Arc<AtomicBool>,
    sink: &Rc<dyn Fn(Output)>,
    clock: &Rc<dyn Clock>,
    fatal_receiver: &Receiver<ApplyError>,
    inbox: &super::transport::Inbox,
) -> Result<StopReason, RunError> {
    let _delivery_guard = DeliveryGuard(inbox);
    inbox.environment.initialize(&options.startup.environment)?;
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(options.limits.memory_bytes);
    runtime.set_max_stack_size(options.limits.stack_bytes);
    let rejections = Rejections::install(&runtime);
    let _rejection_guard = RejectionGuard(&runtime);
    let context = Context::full(&runtime)?;
    let reserve = Rc::new(Reserve::arm(&context, options.limits.memory_bytes)?);
    let _reserve_guard = ReserveGuard(&reserve);
    let watchdog = interrupt_on_stop(&context, shutdown, &reserve);
    // Heap exhaustion raises the shutdown flag, so the interrupt handler above stops JS.
    let state = Rc::new(session(
        options.limits.memory_bytes,
        shutdown,
        &reserve,
        inbox,
    ));
    let _service_guard = ServiceGuard(&state);
    let scheduler = Rc::new(RefCell::new(Scheduler::default()));
    let keys = context.with(|ctx| decode::Keys::new(&ctx).map(Rc::new))?;
    let entries = Entries {
        runtime: &runtime,
        context: &context,
        rejections: &rejections,
        watchdog: &watchdog,
        state: &state,
        sink,
        shutdown,
    };
    let installing = super::host::Installing {
        options,
        updates: &inbox.updates,
        state: &state,
        sink,
        clock,
        scheduler: &scheduler,
        keys: &keys,
    };
    let control = entries.run(|| install(&context, installing))?;
    entries.drain();
    sink(Output::Ready);
    let mut source = Source::Native;
    let mut native_source = NativeSource::Alert;
    let mut pending = None;
    #[cfg(test)]
    let mut heap_request = None;
    while !shutdown.load(Ordering::Acquire) {
        if let Ok(error) = fatal_receiver.try_recv() {
            state.stop(StopReason::Apply, encode::Fatal::Apply(error));
        }
        let fatal = state.take_fatal();
        if let Some(fatal) = fatal {
            inbox.close_deliveries();
            // The handler below may never return.
            state.settle_quit_listener(sink.as_ref());
            entries.turn(|ctx| deliver(ctx, &control, "fatal", encode::fatal(ctx, &fatal)));
            entries.drain();
        }
        if state.stopped() {
            break;
        }
        let mut worked = false;
        if source == Source::Native {
            while let Some(message) = pending.take().or_else(|| receiver.try_recv().ok()) {
                match message {
                    #[cfg(test)]
                    Message::Apply(error) => {
                        state.stop(StopReason::Apply, encode::Fatal::Apply(error));
                    }
                    #[cfg(test)]
                    Message::Heap(reply) => heap_request = Some(reply),
                    Message::Wake => {}
                }
            }
            worked = native_source.deliver(&entries, inbox, &control)?;
        } else {
            let callback = scheduler.borrow_mut().take(source, clock.now());
            if let Some(callback) = callback {
                worked = true;
                entries.turn(|ctx| {
                    callback
                        .restore(ctx)
                        .and_then(|callback| callback.call::<_, ()>(()))
                });
            }
        }
        entries.drain();
        source = source.next();
        if !worked && source == Source::Native && !state.stopped() {
            let timeout = scheduler.borrow().delay(clock.now());
            // Recheck after the other sources: a post may have raced with the native turn.
            // Node admission shares the idle lock; independent ready slots prevent
            // parking, and their producers always send a wake to cover the race.
            if inbox.park()? {
                #[cfg(test)]
                answer_heap_request(&runtime, &mut heap_request, timeout);
                pending = clock.wait(receiver, timeout);
            }
        }
    }
    drop(control);
    Ok(state.reason())
}

/// The run's session, whose service, module, notification, file and HTTP replies arrive
/// in `inbox`, as do socket events, refresh scripts and quit questions.
fn session(
    memory_bytes: usize,
    shutdown: &Arc<AtomicBool>,
    reserve: &Rc<Reserve>,
    inbox: &super::transport::Inbox,
) -> Session {
    Session::new(
        memory_bytes,
        shutdown.clone(),
        reserve.clone(),
        inbox.alerts.clone(),
    )
    .with_services(inbox.clipboard.clone(), inbox.linking.clone())
    .with_dialogs(inbox.dialog.clone())
    .with_modules(inbox.modules.clone())
    .with_notifications(
        inbox.notification_replies.clone(),
        inbox.notification_responses.clone(),
    )
    .with_files(inbox.files.clone())
    .with_http(inbox.http.clone())
    .with_sockets(inbox.sockets.clone())
    .with_refreshes(inbox.refreshes.clone())
    .with_quits(inbox.quits.clone())
}

/// How far off the next timer must be for a heap request to treat JS as quiescent.
///
/// Every JS timer that does real work is far shorter: React's longest is its 300 ms
/// Suspense fallback throttle, the scheduler's are zero-delay, and tooltips, the date
/// field's 500 ms digit timer and animations are native timers that never reach the JS
/// scheduler. A timer this far off is a wake-up for a later event, such as
/// `DateCalendar`'s timer for the next local midnight, and holds no pending work.
#[cfg(test)]
pub(super) const HEAP_REQUEST_HORIZON: std::time::Duration = std::time::Duration::from_secs(60);

/// Answers a pending heap request once JS is quiescent: the inbox is empty and parked,
/// the microtask queue was drained, no immediate is scheduled, and either no timer is
/// scheduled or the next one is due [`HEAP_REQUEST_HORIZON`] or more from now
/// (`timeout` is `None` or at least the horizon; a timer due in less, including one
/// already due, defers the answer until it has run). React then has no pending work
/// and the next JS entry waits for a native message or that far-off timer. Only then
/// does the heap hold nothing but what the app retains.
///
/// It runs on the JS thread, between entries, where no `Ctx` exists, so the runtime
/// lock that `run_gc` and `memory_usage` take is free. The collection runs no
/// bytecode: finalizers are native, and `FinalizationRegistry` callbacks are queued as
/// jobs for the next drain. Test builds only; a production build has no `Heap` message
/// and never forces a collection.
#[cfg(test)]
fn answer_heap_request(
    runtime: &Runtime,
    request: &mut Option<std::sync::mpsc::SyncSender<rquickjs::qjs::JSMemoryUsage>>,
    timeout: Option<std::time::Duration>,
) {
    if timeout.is_none_or(|delay| delay >= HEAP_REQUEST_HORIZON)
        && let Some(reply) = request.take()
    {
        runtime.run_gc();
        // The reply channel has room for its one answer; a test that stopped waiting
        // dropped the receiver, and nothing is left to tell.
        let _ = reply.try_send(runtime.memory_usage());
    }
}

/// Installs the interrupt handler, which stops running JS once `shutdown` is raised
/// and raises it itself when the watchdog finds a bundle spinning on a full heap.
/// Returns the watchdog, which the event loop resets before every entry.
fn interrupt_on_stop(
    context: &Context,
    shutdown: &Arc<AtomicBool>,
    reserve: &Rc<Reserve>,
) -> Rc<Watchdog> {
    let interrupt = shutdown.clone();
    let interrupt_reserve = reserve.clone();
    let watchdog = Rc::new(Watchdog::new(reserve.bytes()));
    let interrupt_watchdog = watchdog.clone();
    // A bundle that swallows every allocation failure on a full heap never reaches
    // native again; the watchdog stops it as exhausted, which the stop's
    // classification reports as `OutOfMemory`. Once raised the flag stays raised, so
    // every later interrupt check unwinds again. Releasing the reserve first gives the
    // engine room for its uncatchable error.
    heap_probe::set_interrupt_handler(context, move |probe| {
        if !interrupt.load(Ordering::Acquire)
            && interrupt_watchdog.check(|bytes| probe.has_headroom(bytes))
        {
            interrupt_reserve.mark_exhausted();
            interrupt.store(true, Ordering::Release);
        }
        let stop = interrupt.load(Ordering::Acquire);
        if stop {
            interrupt_reserve.release();
        }
        stop
    });
    watchdog
}

/// Brackets every JS entry (the initial script, a native turn, or a microtask drain)
/// with the watchdog, so each one starts with no refusals counted and its end is
/// judged for a run of starved entries.
struct Entries<'run> {
    runtime: &'run Runtime,
    context: &'run Context,
    rejections: &'run Rejections,
    watchdog: &'run Watchdog,
    state: &'run Rc<Session>,
    sink: &'run Rc<dyn Fn(Output)>,
    shutdown: &'run AtomicBool,
}

impl Entries<'_> {
    /// Runs `body` as one entry and returns what it returned.
    fn run<T>(&self, body: impl FnOnce() -> T) -> T {
        self.watchdog.reset();
        let result = body();
        self.finish();
        result
    }

    /// Runs one native turn: calls into JS and reports what escaped it.
    fn turn(&self, body: impl for<'js> FnOnce(&Ctx<'js>) -> rquickjs::Result<()>) {
        self.run(|| {
            self.context.with(|ctx| {
                checked(&ctx, body(&ctx), self.sink.as_ref(), self.state);
            });
        });
    }

    /// Runs the pending microtasks as one entry, which ends the task they follow. Reporting
    /// the unhandled rejections reads the reasons' properties, which can run JS, so it
    /// belongs to the drain.
    fn drain(&self) {
        self.run(|| {
            drain(self.runtime, self.sink.as_ref(), self.state, self.shutdown);
            self.rejections
                .report(self.context, self.sink.as_ref(), self.state);
        });
        self.state.settle_quit_listener(self.sink.as_ref());
    }

    /// Ends an entry, with no JS running. Stops the session as exhausted when the
    /// watchdog finds the entry was the last of a run of starved entries, so a bundle
    /// that spreads its retries on a full heap over many short entries stops as one
    /// that retries within a single entry does. A stopped session or a raised stop
    /// flag runs no more JS, so nothing is probed then.
    fn finish(&self) {
        if self.state.stopped() || self.shutdown.load(Ordering::Acquire) {
            return;
        }
        if self
            .watchdog
            .finish(|bytes| self.context.with(|ctx| has_headroom(&ctx, bytes)))
        {
            self.state.exhaust();
        }
    }
}

/// True when the engine heap could hold a string of `bytes` bytes right now. The
/// string is freed as soon as it is made; a refusal leaves the engine's out-of-memory
/// value pending, which is cleared here. This safe probe needs JS to be idle, which
/// is why the interrupt handler uses the heap probe instead.
fn has_headroom(ctx: &Ctx<'_>, bytes: NonZeroUsize) -> bool {
    let fits = rquickjs::String::from_str(ctx.clone(), &" ".repeat(bytes.get())).is_ok();
    if !fits {
        let _ = ctx.catch();
    }
    fits
}

#[cfg(test)]
mod rotation_tests {
    use super::NativeSource;

    /// One turn looks at every source once and comes back to where it started, so a
    /// source added to the rotation is also counted.
    #[test]
    fn a_turn_visits_every_source_once() {
        let mut visited = Vec::new();
        let mut source = NativeSource::Alert;
        for _ in 0..NativeSource::COUNT {
            assert!(!visited.contains(&source), "{source:?} twice");
            visited.push(source);
            source = source.next();
        }
        assert_eq!(source, NativeSource::Alert);
        assert!(visited.contains(&NativeSource::Dialog));
        assert!(visited.contains(&NativeSource::NotificationReply));
        assert!(visited.contains(&NativeSource::NotificationResponse));
        assert!(visited.contains(&NativeSource::Files));
        assert!(visited.contains(&NativeSource::Refresh));
        assert!(visited.contains(&NativeSource::Quit));
        assert!(visited.contains(&NativeSource::Socket));
    }
}
