use super::{
    ApplyError, Arc, AtomicBool, Duration, Error, Event, Instant, JoinHandle, Mutex, Options,
    Ordering, Output, Rc, Receiver, StopReason, SyncSender, mpsc, run, thread,
};

pub(super) enum Message {
    #[cfg(test)]
    Apply(ApplyError),
    /// Asks for the engine heap after a full collection, answered on the reply channel
    /// once JS is quiescent; see `runtime::answer_heap_request`.
    #[cfg(test)]
    Heap(SyncSender<rquickjs::qjs::JSMemoryUsage>),
    Wake,
}

pub(super) struct FatalSlot {
    sender: SyncSender<ApplyError>,
    accepted: AtomicBool,
}

/// Wake slots. Every message on the channel is equivalent ("look again"), so a full
/// channel already guarantees that JS will re-check the log; a few slots absorb wakes
/// from shutdown and fatal delivery without ever refusing an event.
const WAKE_CAPACITY: usize = 4;

/// One mutex protects both admission and the empty-to-idle transition.
pub(super) struct Inbox {
    log: Mutex<crate::log::EventLog>,
    pub(super) alerts: Arc<AlertSlot>,
    pub(super) clipboard: Arc<ClipboardSlot>,
    pub(super) linking: Arc<LinkSlot>,
    pub(super) environment: EnvironmentSlot,
}

/// Independent of `EventLog`: ordered presses must never seal environment samples.
#[derive(Default)]
pub(super) struct EnvironmentSlot(Mutex<EnvironmentState>);

#[derive(Default)]
struct EnvironmentState {
    mailbox: Option<EnvironmentMailbox>,
    closed: bool,
}

struct EnvironmentMailbox {
    latest: tansy_core::EnvironmentSnapshot,
    pending: bool,
}

impl EnvironmentSlot {
    pub(super) fn initialize(
        &self,
        initial: &tansy_core::EnvironmentSnapshot,
    ) -> Result<(), Error> {
        let mut state = self.0.lock().map_err(|_| Error::Thread)?;
        if !state.closed && state.mailbox.is_none() {
            state.mailbox = Some(EnvironmentMailbox {
                latest: initial.clone(),
                pending: false,
            });
        }
        Ok(())
    }

    pub(super) fn post(&self, snapshot: tansy_core::EnvironmentSnapshot) -> Result<bool, Error> {
        let mut state = self.0.lock().map_err(|_| Error::Thread)?;
        // An uninitialized or closed slot cannot admit samples.
        let mailbox = state.mailbox.as_mut().ok_or(Error::Stopped)?;
        snapshot
            .validate(&[mailbox.latest.root])
            .map_err(Error::Environment)?;
        if snapshot.revision <= mailbox.latest.revision {
            return Ok(false);
        }
        mailbox.latest = snapshot;
        mailbox.pending = true;
        Ok(true)
    }

    pub(super) fn take(&self) -> Result<Option<tansy_core::EnvironmentSnapshot>, Error> {
        let mut state = self.0.lock().map_err(|_| Error::Thread)?;
        match state.mailbox.as_mut() {
            Some(mailbox) => {
                if std::mem::take(&mut mailbox.pending) {
                    Ok(Some(mailbox.latest.clone()))
                } else {
                    Ok(None)
                }
            }
            None => Ok(None),
        }
    }

    fn pending(&self) -> Result<bool, Error> {
        Ok(self
            .0
            .lock()
            .map_err(|_| Error::Thread)?
            .mailbox
            .as_ref()
            .is_some_and(|mailbox| mailbox.pending))
    }

    pub(super) fn close(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.closed = true;
            state.mailbox = None;
        }
    }
}

/// A native service whose one admitted request is answered through a [`ReplySlot`].
/// Only the marker types below implement it. The module is private, so nothing outside
/// this crate can name or implement it.
pub trait Service {
    /// Request token that a completion must echo.
    type Id: Copy + PartialEq + std::fmt::Debug;

    /// What admission recorded about the request, used to check its completion.
    type Operation;

    /// Completion handed to JS: the backend result or a service error.
    type Outcome;

    /// Refusal returned to the native caller; the reservation stays as it was.
    type Rejection: Into<Error>;

    /// Refusal for a token that is not the pending, unanswered request.
    const STALE: Self::Rejection;

    /// Whether an accepted completion wakes JS from the slot itself.
    const WAKES: bool;

    /// Prefix of the completion endpoint's name in `Debug` output.
    const NAME: &'static str;

    /// Checks a completion against its admitted operation and may rewrite it in place.
    /// It borrows the outcome so that a refused one, which may be a large string, is
    /// dropped by the caller after the slot lock is released.
    ///
    /// # Errors
    /// Returns the refusal for a completion that the native side must not deliver.
    fn admit(
        operation: &Self::Operation,
        outcome: &mut Self::Outcome,
    ) -> Result<(), Self::Rejection>;
}

/// `alert()`: completed through [`Handle::alert_result`] only.
pub struct Alert;

impl Service for Alert {
    type Id = tansy_core::AlertRequestId;

    /// The request's button count.
    type Operation = usize;

    type Outcome = Result<tansy_core::AlertResult, tansy_core::AlertServiceError>;

    type Rejection = tansy_core::AlertReplyError;

    const STALE: Self::Rejection = tansy_core::AlertReplyError;

    // `Handle::alert_result`, the only completion path, sends the wake itself.
    const WAKES: bool = false;

    const NAME: &'static str = "Alert";

    // JS is told: `docs/host.md` maps an index past the request's buttons to the
    // `invalid_button` rejection, so the slot stores that error instead of refusing.
    fn admit(buttons: &usize, outcome: &mut Self::Outcome) -> Result<(), Self::Rejection> {
        if let Ok(tansy_core::AlertResult::Button { index }) = *outcome
            && index >= *buttons
        {
            *outcome = Err(tansy_core::AlertServiceError::InvalidButton);
        }
        Ok(())
    }
}

/// Clipboard requests: completed through a [`ClipboardReply`] endpoint.
pub struct Clipboard;

impl Service for Clipboard {
    type Id = tansy_core::ClipboardRequestId;

    /// True for `get_string`, false for `set_string`.
    type Operation = bool;

    type Outcome = Result<tansy_core::ClipboardResult, tansy_core::HostApiError>;

    type Rejection = tansy_core::HostApiReplyError;

    const STALE: Self::Rejection = tansy_core::HostApiReplyError::Token;

    // The endpoint is used without a `Handle`, so the slot must wake JS.
    const WAKES: bool = true;

    const NAME: &'static str = "Clipboard";

    // The native backend is told: a wrong-kind or oversized result is its own bug.
    fn admit(reads: &bool, outcome: &mut Self::Outcome) -> Result<(), Self::Rejection> {
        match (&*outcome, *reads) {
            (Err(_), _) | (Ok(tansy_core::ClipboardResult::Written), false) => Ok(()),
            (Ok(tansy_core::ClipboardResult::String(text)), true)
                if text.len() <= tansy_core::MAX_CLIPBOARD_BYTES =>
            {
                Ok(())
            }
            (Ok(tansy_core::ClipboardResult::String(_)), true) => {
                Err(tansy_core::HostApiReplyError::TooLarge)
            }
            _ => Err(tansy_core::HostApiReplyError::Kind),
        }
    }
}

/// Linking requests: completed through a [`LinkReply`] endpoint.
pub struct Link;

impl Service for Link {
    type Id = tansy_core::LinkRequestId;

    type Operation = tansy_core::LinkOperation;

    type Outcome = Result<tansy_core::LinkResult, tansy_core::HostApiError>;

    type Rejection = tansy_core::HostApiReplyError;

    const STALE: Self::Rejection = tansy_core::HostApiReplyError::Token;

    // The endpoint is used without a `Handle`, so the slot must wake JS.
    const WAKES: bool = true;

    const NAME: &'static str = "Link";

    // The native backend is told: a wrong-kind result is its own bug.
    fn admit(
        operation: &tansy_core::LinkOperation,
        outcome: &mut Self::Outcome,
    ) -> Result<(), Self::Rejection> {
        match outcome {
            Ok(result) => result.validate(*operation),
            Err(_) => Ok(()),
        }
    }
}

struct Pending<S: Service> {
    id: S::Id,
    operation: S::Operation,
    result: Option<S::Outcome>,
}

/// Holds the one admitted request of a service and its completion until JS takes it.
/// Completion never blocks on JS or on event capacity.
pub(super) struct ReplySlot<S: Service> {
    pending: Mutex<Option<Pending<S>>>,
    // Installed by `connect` only when `S::WAKES`; stays empty otherwise.
    wake: Mutex<Option<SyncSender<Message>>>,
}

pub(super) type AlertSlot = ReplySlot<Alert>;

pub(super) type ClipboardSlot = ReplySlot<Clipboard>;

pub(super) type LinkSlot = ReplySlot<Link>;

impl<S: Service> Default for ReplySlot<S> {
    fn default() -> Self {
        Self {
            pending: Mutex::new(None),
            wake: Mutex::new(None),
        }
    }
}

impl<S: Service> ReplySlot<S> {
    /// Gives the slot the runtime's wake channel when `S::WAKES`, and does nothing
    /// otherwise, so `S::WAKES` alone decides whether the slot wakes JS.
    pub(super) fn connect(&self, sender: &SyncSender<Message>) -> Result<(), Error> {
        if S::WAKES {
            *self.wake.lock().map_err(|_| Error::Thread)? = Some(sender.clone());
        }
        Ok(())
    }

    /// Takes the pending lock once.
    pub(super) fn reserve(&self, id: S::Id, operation: S::Operation) -> Result<(), Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        debug_assert!(held.is_none(), "admission owns the single reservation");
        *held = Some(Pending {
            id,
            operation,
            result: None,
        });
        Ok(())
    }

    /// Checks and stores the completion under the pending lock, then, when `S::WAKES`,
    /// releases it before taking the wake lock. The two locks never nest.
    pub(super) fn complete(&self, id: S::Id, mut result: S::Outcome) -> Result<(), Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        let pending = held
            .as_mut()
            .filter(|pending| pending.id == id && pending.result.is_none())
            .ok_or(S::STALE)
            .map_err(Into::into)?;
        S::admit(&pending.operation, &mut result).map_err(Into::into)?;
        pending.result = Some(result);
        drop(held);
        if S::WAKES
            && let Some(sender) = self.wake.lock().map_err(|_| Error::Thread)?.as_ref()
        {
            let _ = sender.try_send(Message::Wake);
        }
        Ok(())
    }

    /// Takes the pending lock once; a taken completion frees the reservation.
    pub(super) fn take(&self) -> Result<Option<S::Outcome>, Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        let result = held.as_mut().and_then(|pending| pending.result.take());
        if result.is_some() {
            *held = None;
        }
        Ok(result)
    }

    /// Takes the pending lock once.
    fn ready(&self) -> Result<bool, Error> {
        Ok(self
            .pending
            .lock()
            .map_err(|_| Error::Thread)?
            .as_ref()
            .is_some_and(|pending| pending.result.is_some()))
    }

    /// Takes the pending lock once.
    pub(super) fn clear(&self) {
        if let Ok(mut held) = self.pending.lock() {
            *held = None;
        }
    }
}

/// Reliable completion endpoint for one admitted request of service `S`.
/// Retaining an endpoint does not retain a JS resolver or permit another request.
pub struct Reply<S: Service> {
    pub(super) slot: Arc<ReplySlot<S>>,
    pub(super) id: S::Id,
}

/// Completion endpoint of one admitted clipboard request. `complete` takes a
/// `Result<ClipboardResult, HostApiError>`.
pub type ClipboardReply = Reply<Clipboard>;

/// Completion endpoint of one admitted linking request. `complete` takes a
/// `Result<LinkResult, HostApiError>`.
pub type LinkReply = Reply<Link>;

impl<S: Service> Clone for Reply<S> {
    fn clone(&self) -> Self {
        Self {
            slot: self.slot.clone(),
            id: self.id,
        }
    }
}

impl<S: Service> std::fmt::Debug for Reply<S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Prints `ClipboardReply { .. }` and `LinkReply { .. }`, the alias names hosts use.
        formatter.write_str(S::NAME)?;
        formatter
            .debug_struct("Reply")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl<S: Service> Reply<S> {
    /// Stores a validated completion without blocking on JS or event queue capacity.
    ///
    /// # Errors
    /// Returns a typed host reply error for stale, duplicate, oversized or wrong-kind results,
    /// or Thread if an unexpected Rust failure poisoned transport storage.
    pub fn complete(&self, result: S::Outcome) -> Result<(), Error> {
        self.slot.complete(self.id, result)
    }
}

impl Inbox {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            log: Mutex::new(crate::log::EventLog::new(capacity)),
            alerts: Arc::default(),
            clipboard: Arc::default(),
            linking: Arc::default(),
            environment: EnvironmentSlot::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn with_budgets(capacity: usize, budgets: crate::log::Budgets) -> Self {
        Self {
            log: Mutex::new(crate::log::EventLog::with_budgets(capacity, budgets)),
            alerts: Arc::default(),
            clipboard: Arc::default(),
            linking: Arc::default(),
            environment: EnvironmentSlot::default(),
        }
    }

    /// Admits an event of either class. Ordered and latest posts wake an idle JS thread
    /// the same way.
    pub(super) fn post(&self, event: Event, sender: &SyncSender<Message>) -> Result<(), Error> {
        let (wake, displaced) = {
            let mut log = self.log.lock().map_err(|_| Error::Thread)?;
            let posted = log.post(event);
            // Tail caps sit above every bound the tree enforces, so reaching one means a
            // producer posted for nodes it never retired.
            debug_assert!(
                !matches!(posted, Err(Error::StateFull { .. })),
                "latest-value backstop reached: {posted:?}"
            );
            // Only an admitted post may claim the idle flag: a refused one has nothing
            // to wake JS for, and claiming the flag would leave the next admitted post
            // without a wake while JS stays parked.
            let displaced = posted?;
            (log.take_idle(), displaced)
        };
        // A displaced value may be a large string; free it after the lock is released.
        drop(displaced);
        if wake {
            // Full means a wake is already pending. Never nest the channel lock with the log.
            let _ = sender.try_send(Message::Wake);
        }
        Ok(())
    }

    /// Removes every held value of the nodes' latest channels. Never wakes JS.
    pub(super) fn retire(&self, nodes: &[tansy_core::NodeId]) -> Result<(), Error> {
        let retired = self.log.lock().map_err(|_| Error::Thread)?.retire(nodes);
        drop(retired);
        Ok(())
    }

    pub(super) fn pop(&self) -> Result<Option<Event>, Error> {
        Ok(self.log.lock().map_err(|_| Error::Thread)?.pop())
    }

    pub(super) fn park(&self) -> Result<bool, Error> {
        if self.environment.pending()?
            || self.alerts.ready()?
            || self.clipboard.ready()?
            || self.linking.ready()?
        {
            return Ok(false);
        }
        Ok(self.log.lock().map_err(|_| Error::Thread)?.park())
    }
}

struct Shared {
    inbox: Arc<Inbox>,
    fatal: Arc<FatalSlot>,
    sender: SyncSender<Message>,
    shutdown: Arc<AtomicBool>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.sender.try_send(Message::Wake);
        if let Ok(join) = self.join.get_mut()
            && let Some(thread) = join.take()
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// Cloneable Send handle. Dropping its last clone interrupts and joins the JS thread.
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
}

impl Handle {
    /// Replaces the sole pending environment snapshot without sealing node events.
    /// Stale/equal revisions are ignored; accepted samples wake idle JS.
    ///
    /// # Errors
    /// Returns `Environment` for invalid root/payload, Stopped after fatal/shutdown,
    /// or Thread for an unexpected poisoned transport mutex.
    pub fn environment(&self, snapshot: tansy_core::EnvironmentSnapshot) -> Result<(), Error> {
        self.running()?;
        if self.shared.inbox.environment.post(snapshot)? {
            // Always wake: a post racing the separate EventLog park check is retained.
            let _ = self.shared.sender.try_send(Message::Wake);
        }
        Ok(())
    }

    /// Stores the current alert completion independently of event capacity and wakes JS.
    /// Duplicate/stale tokens are refused; invalid button indices become service errors.
    ///
    /// # Errors
    /// Returns Stopped after shutdown/fatal, `AlertReply` for stale/duplicate tokens,
    /// or Thread on an unexpected poisoned transport mutex.
    pub fn alert_result(
        &self,
        id: tansy_core::AlertRequestId,
        result: Result<tansy_core::AlertResult, tansy_core::AlertServiceError>,
    ) -> Result<(), Error> {
        self.running()?;
        self.shared.inbox.alerts.complete(id, result)?;
        let _ = self.shared.sender.try_send(Message::Wake);
        Ok(())
    }

    /// Completes the pending clipboard request without waiting for JS.
    ///
    /// # Errors
    /// Returns Stopped after shutdown, `HostApiReply` for invalid completions, or Thread
    /// for unexpected poisoned storage.
    pub fn clipboard_result(
        &self,
        id: tansy_core::ClipboardRequestId,
        result: Result<tansy_core::ClipboardResult, tansy_core::HostApiError>,
    ) -> Result<(), Error> {
        self.running()?;
        self.shared.inbox.clipboard.complete(id, result)
    }

    /// Completes the pending linking request without waiting for JS.
    ///
    /// # Errors
    /// Returns Stopped after shutdown, `HostApiReply` for invalid completions, or Thread
    /// for unexpected poisoned storage.
    pub fn linking_result(
        &self,
        id: tansy_core::LinkRequestId,
        result: Result<tansy_core::LinkResult, tansy_core::HostApiError>,
    ) -> Result<(), Error> {
        self.running()?;
        self.shared.inbox.linking.complete(id, result)
    }

    /// Queues a native event without waiting for JS execution, by its kind's delivery
    /// class. An ordered event joins the FIFO. A latest event replaces its (node,
    /// channel) key's pending value in place unless an ordered event was posted after
    /// that value, in which case it is queued behind that event. Either kind wakes an
    /// idle JS thread. The ordering rules are in `docs/protocol.md`, Event delivery.
    ///
    /// Selection snapshots use the independent `selection` channel on list nodes.
    /// They coalesce by keeping the newest payload and combining `sync` with logical AND; retiring a
    /// windowed selectable list discards both its `range` and `selection` channels.
    /// This is the one posting surface for every native producer, sliders included: a
    /// `value_change` snapshot ([`tansy_core::ValueChange`]) is latest on the node's
    /// `value` channel, and a replacement keeps `sync` only if both snapshots had it;
    /// `slide_start` and `slide_end` are ordered, so a `slide_end` posted after a
    /// `value_change` pops after that value.
    ///
    /// # Errors
    /// Returns `QueueFull` without queuing an ordered event, `StateFull` without queuing
    /// a latest event, `Stopped` after shutdown or a fatal, or `Thread` if an unexpected
    /// Rust failure poisoned the log mutex. Debug builds also assert on `StateFull`,
    /// which only a producer that never retires destroyed nodes can reach.
    pub fn event(&self, event: Event) -> Result<(), Error> {
        self.running()?;
        self.shared.inbox.post(event, &self.shared.sender)
    }

    /// Discards every pending latest value of these nodes and frees its budget. Call it
    /// with the destroyed nodes of an applied batch that own a latest channel. Unknown
    /// nodes are ignored, and it costs O(1) when no latest value is pending.
    ///
    /// # Errors
    /// Returns `Stopped` after shutdown or a fatal, or `Thread` if an unexpected Rust
    /// failure poisoned the log mutex.
    pub fn retire(&self, nodes: &[tansy_core::NodeId]) -> Result<(), Error> {
        self.running()?;
        self.shared.inbox.retire(nodes)
    }

    fn running(&self) -> Result<(), Error> {
        if self.shared.shutdown.load(Ordering::Acquire)
            || self.shared.fatal.accepted.load(Ordering::Acquire)
        {
            return Err(Error::Stopped);
        }
        Ok(())
    }

    /// Latches the first fatal rejection independently of the bounded event queue.
    /// Later events are rejected and cannot overtake it; duplicate fatals are ignored.
    ///
    /// # Errors
    /// Returns Stopped after shutdown or when the runtime has exited.
    pub fn apply_error(&self, error: ApplyError) -> Result<(), Error> {
        if self.shared.shutdown.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        if self
            .shared
            .fatal
            .accepted
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.shared.inbox.environment.close();
            self.shared
                .fatal
                .sender
                .try_send(error)
                .map_err(|_| Error::Stopped)?;
        }
        let _ = self.shared.sender.try_send(Message::Wake);
        Ok(())
    }

    /// Interrupts execution, including an infinite script, and wakes an idle runtime.
    pub fn shutdown(&self) {
        self.shared.inbox.environment.close();
        self.shared.shutdown.store(true, Ordering::Release);
        let _ = self.shared.sender.try_send(Message::Wake);
    }

    /// Asks the JS thread for its engine heap after a full collection, taken the next
    /// time JS is quiescent. The answer arrives on the returned channel; the channel is
    /// closed without an answer if the runtime stops first.
    #[cfg(test)]
    pub(super) fn collected_heap(&self) -> Result<Receiver<rquickjs::qjs::JSMemoryUsage>, Error> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.shared
            .sender
            .send(Message::Heap(reply))
            .map_err(|_| Error::Stopped)?;
        Ok(answer)
    }

    /// Waits for thread termination; call shutdown first when the app is still running.
    ///
    /// # Errors
    /// Returns Thread if the Rust thread failed unexpectedly.
    pub fn join(&self) -> Result<(), Error> {
        let thread = self.shared.join.lock().map_err(|_| Error::Thread)?.take();
        if let Some(thread) = thread {
            if thread.thread().id() == thread::current().id() {
                return Err(Error::Thread);
            }
            thread.join().map_err(|_| Error::Thread)?;
        }
        Ok(())
    }
}

/// Spawns a dedicated OS thread; all engine objects are created and dropped there.
///
/// # Errors
/// Rejects invalid limits or an OS thread creation failure. Engine failures arrive at the sink.
pub fn spawn(options: Options, sink: impl Fn(Output) + Send + 'static) -> Result<Handle, Error> {
    if options.limits.memory_bytes == 0
        || options.limits.stack_bytes == 0
        || options.limits.stack_bytes > 1024 * 1024
        || options.limits.message_capacity == 0
    {
        return Err(Error::Limits);
    }
    if options.startup.version != tansy_core::PROTOCOL_VERSION {
        return Err(Error::StartupVersion(options.startup.version));
    }
    options
        .startup
        .environment
        .validate(&options.startup.roots)?;
    let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    let inbox = Arc::new(Inbox::new(options.limits.message_capacity));
    inbox.environment.initialize(&options.startup.environment)?;
    inbox.alerts.connect(&sender)?;
    inbox.clipboard.connect(&sender)?;
    inbox.linking.connect(&sender)?;
    let thread_inbox = inbox.clone();
    let shutdown = Arc::new(AtomicBool::new(false));
    let interrupt = shutdown.clone();
    let (fatal_sender, fatal_receiver) = mpsc::sync_channel(1);
    let fatal = Arc::new(FatalSlot {
        sender: fatal_sender,
        accepted: AtomicBool::new(false),
    });
    let thread = thread::Builder::new()
        .name("tansy-js".into())
        .stack_size(4 * 1024 * 1024)
        .spawn(move || {
            let sink: Rc<dyn Fn(Output)> = Rc::new(sink);
            let clock: Rc<dyn Clock> = Rc::new(RealClock::new());
            let result = run(
                options,
                &receiver,
                &interrupt,
                &sink,
                &clock,
                &fatal_receiver,
                &thread_inbox,
            );
            interrupt.store(true, Ordering::Release);
            match result {
                Ok(reason) => sink(Output::Stopped(reason)),
                Err(error) => {
                    sink(Output::Exception {
                        message: error.to_string(),
                        stack: String::new(),
                        rejection: false,
                    });
                    sink(Output::Stopped(StopReason::Engine));
                }
            }
        })?;
    Ok(Handle {
        shared: Arc::new(Shared {
            inbox,
            fatal,
            sender,
            shutdown,
            join: Mutex::new(Some(thread)),
        }),
    })
}

pub(super) trait Clock {
    fn now(&self) -> f64;
    fn wait(&self, receiver: &Receiver<Message>, delay: Option<Duration>) -> Option<Message>;
}

pub(super) struct RealClock(Instant);

impl RealClock {
    pub(super) fn new() -> Self {
        Self(Instant::now())
    }
}

impl Clock for RealClock {
    fn now(&self) -> f64 {
        self.0.elapsed().as_secs_f64() * 1000.0
    }
    fn wait(&self, receiver: &Receiver<Message>, delay: Option<Duration>) -> Option<Message> {
        match delay {
            Some(delay) => receiver.recv_timeout(delay).ok(),
            None => receiver.recv().ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event() -> Result<Event, tansy_core::ValueError> {
        Ok(Event {
            node: tansy_core::NodeId::new(0)?,
            kind: tansy_core::EventKind::Press,
        })
    }

    #[test]
    fn post_before_park_prevents_wait_and_only_idle_posts_wake()
    -> Result<(), Box<dyn std::error::Error>> {
        let inbox = Inbox::new(3);
        let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        assert!(inbox.pop()?.is_none());
        inbox.post(event()?, &sender)?;
        assert!(!inbox.park()?);
        assert!(receiver.try_recv().is_err());
        assert!(inbox.pop()?.is_some());
        assert!(inbox.park()?);
        inbox.post(event()?, &sender)?;
        inbox.post(event()?, &sender)?;
        assert!(matches!(receiver.try_recv()?, Message::Wake));
        assert!(receiver.try_recv().is_err());
        Ok(())
    }

    fn text(node: u64, revision: u64) -> Result<Event, Box<dyn std::error::Error>> {
        let caret = tansy_core::TextSelection {
            anchor: tansy_core::editing::Utf16Offset(0),
            head: tansy_core::editing::Utf16Offset(0),
        };
        Ok(Event {
            node: tansy_core::NodeId::new(node)?,
            kind: tansy_core::EventKind::ChangeText(tansy_core::TextChange::new(
                format!("rev {revision}"),
                revision,
                caret,
                None,
            )?),
        })
    }

    #[test]
    fn latest_posts_wake_an_idle_thread_like_ordered_posts()
    -> Result<(), Box<dyn std::error::Error>> {
        let inbox = Inbox::new(3);
        let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        // A pending latest value keeps JS from parking.
        inbox.post(text(1, 1)?, &sender)?;
        assert!(!inbox.park()?);
        assert!(receiver.try_recv().is_err());
        assert!(inbox.pop()?.is_some());
        // Parked: the first latest post wakes, and a replacement in place does not
        // send a second wake for the same idle period.
        assert!(inbox.park()?);
        inbox.post(text(1, 2)?, &sender)?;
        inbox.post(text(1, 3)?, &sender)?;
        assert!(matches!(receiver.try_recv()?, Message::Wake));
        assert!(receiver.try_recv().is_err());
        assert_eq!(inbox.pop()?, Some(text(1, 3)?));
        assert!(inbox.pop()?.is_none());
        Ok(())
    }

    #[test]
    fn retire_neither_wakes_nor_leaves_values() -> Result<(), Box<dyn std::error::Error>> {
        let inbox = Inbox::new(3);
        let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        inbox.post(text(1, 1)?, &sender)?;
        inbox.retire(&[tansy_core::NodeId::new(1)?])?;
        assert!(receiver.try_recv().is_err());
        assert!(inbox.pop()?.is_none());
        assert!(inbox.park()?);
        Ok(())
    }

    #[test]
    fn a_refused_post_leaves_the_wake_for_the_next_admitted_one()
    -> Result<(), Box<dyn std::error::Error>> {
        // Capacity 0 refuses every ordered post even while the log is empty; latest
        // posts are not counted against it.
        let inbox = Inbox::new(0);
        let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        assert!(inbox.park()?);
        assert!(matches!(
            inbox.post(event()?, &sender),
            Err(Error::QueueFull { .. })
        ));
        assert!(receiver.try_recv().is_err());
        inbox.post(text(1, 1)?, &sender)?;
        assert!(matches!(receiver.try_recv()?, Message::Wake));
        Ok(())
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "latest-value backstop reached")]
    fn reaching_a_tail_backstop_asserts_in_debug_builds() {
        let inbox = Inbox::with_budgets(
            3,
            crate::log::Budgets {
                sealed_bytes: 1024,
                tail_keys: 1,
                tail_bytes: 1024,
            },
        );
        let (sender, _receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        let posted = text(1, 1)
            .and_then(|first| Ok(inbox.post(first, &sender)?))
            .and_then(|()| text(2, 1))
            .map(|second| inbox.post(second, &sender));
        // Reached only if the assertion did not fire.
        assert!(posted.is_err(), "{posted:?}");
    }

    #[test]
    fn every_post_and_retire_is_stopped_after_a_latch() -> Result<(), Box<dyn std::error::Error>> {
        let (sender, receiver) = mpsc::channel();
        let (resume, blocked) = mpsc::channel::<()>();
        let blocked = Mutex::new(blocked);
        let options = Options {
            source: "console.log('blocked')".into(),
            name: "stopped.js".into(),
            startup: tansy_core::Startup {
                version: tansy_core::PROTOCOL_VERSION,
                roots: vec![tansy_core::NodeId::new(0)?],
                environment: tansy_core::EnvironmentSnapshot {
                    root: tansy_core::NodeId::new(0)?,
                    revision: 0,
                    color_scheme: None,
                    titlebar: tansy_core::Titlebar::default(),
                    locale: std::sync::Arc::new(tansy_core::Locale::en_us()),
                    window: tansy_core::WindowDimensions {
                        width: 640.0,
                        height: 480.0,
                        scale: 1.0,
                        font_scale: 1.0,
                    },
                },
            },
            limits: crate::Limits::default(),
        };
        let handle = spawn(options, move |output| {
            let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
            let _ = sender.send(output);
            if pause {
                let _ = blocked.lock().map(|receiver| receiver.recv());
            }
        })?;
        // The JS thread is now held inside the sink, so nothing pops behind our back.
        assert!(matches!(receiver.recv()?, Output::Console { .. }));
        handle.event(text(1, 1)?)?;
        handle.apply_error(ApplyError::Batch {
            reason: tansy_core::Reason::Revision,
        })?;
        assert!(matches!(handle.event(text(1, 2)?), Err(Error::Stopped)));
        assert!(matches!(handle.event(text(2, 1)?), Err(Error::Stopped)));
        assert!(matches!(handle.event(event()?), Err(Error::Stopped)));
        assert!(matches!(
            handle.retire(&[tansy_core::NodeId::new(1)?]),
            Err(Error::Stopped)
        ));
        handle.shutdown();
        assert!(matches!(handle.event(text(3, 1)?), Err(Error::Stopped)));
        assert!(matches!(handle.retire(&[]), Err(Error::Stopped)));
        // Only the value posted before both latches was inserted.
        assert_eq!(handle.shared.inbox.pop()?, Some(text(1, 1)?));
        assert!(handle.shared.inbox.pop()?.is_none());
        resume.send(())?;
        handle.join()?;
        Ok(())
    }

    #[test]
    fn poisoned_log_returns_typed_errors() -> Result<(), Box<dyn std::error::Error>> {
        let inbox = Inbox::new(1);
        let poisoned = std::panic::catch_unwind(|| -> Result<(), Error> {
            let _guard = inbox.log.lock().map_err(|_| Error::Thread)?;
            // Deliberately unwind while locked to test the poison error path.
            panic!("test poison");
        });
        assert!(poisoned.is_err());
        let (sender, _) = mpsc::sync_channel(4);
        assert!(matches!(inbox.post(event()?, &sender), Err(Error::Thread)));
        assert!(matches!(inbox.pop(), Err(Error::Thread)));
        assert!(matches!(inbox.park(), Err(Error::Thread)));
        assert!(matches!(inbox.retire(&[]), Err(Error::Thread)));
        assert!(matches!(
            inbox.post(text(1, 1)?, &sender),
            Err(Error::Thread)
        ));
        Ok(())
    }
}

#[cfg(test)]
mod alert_tests {
    use super::*;
    use tansy_core::{AlertDismissReason, AlertRequestId, AlertResult};

    #[test]
    fn reliable_slot_retains_only_one_reply_and_validates_tokens()
    -> Result<(), Box<dyn std::error::Error>> {
        let slot = AlertSlot::default();
        let first = AlertRequestId::FIRST;
        let next = first.next().ok_or("identity exhausted")?;
        let result = Ok(AlertResult::Dismissed {
            reason: AlertDismissReason::NativeCancelled,
        });
        assert!(matches!(
            slot.complete(first, result),
            Err(Error::AlertReply(_))
        ));
        slot.reserve(first, 1)?;
        assert!(slot.take()?.is_none());
        assert!(matches!(
            slot.complete(next, result),
            Err(Error::AlertReply(_))
        ));
        slot.complete(first, result)?;
        assert!(matches!(
            slot.complete(first, result),
            Err(Error::AlertReply(_))
        ));
        assert_eq!(slot.take()?, Some(result));
        assert!(slot.take()?.is_none());
        assert!(matches!(
            slot.complete(first, result),
            Err(Error::AlertReply(_))
        ));
        slot.reserve(next, 1)?;
        slot.clear();
        assert!(matches!(
            slot.complete(next, result),
            Err(Error::AlertReply(_))
        ));
        Ok(())
    }
}

#[cfg(test)]
mod reply_tests {
    use super::*;
    use tansy_core::{
        AlertRequestId, AlertResult, AlertServiceError, ClipboardRequestId, ClipboardResult,
        HostApiError, HostApiReplyError, LinkOperation, LinkRequestId, LinkResult,
    };

    // Connects the slot exactly as `spawn` does.
    fn connect<S: Service>(slot: &ReplySlot<S>) -> Result<Receiver<Message>, Error> {
        let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
        slot.connect(&sender)?;
        Ok(receiver)
    }

    fn wakes(receiver: &Receiver<Message>) -> usize {
        receiver
            .try_iter()
            .filter(|message| matches!(message, Message::Wake))
            .count()
    }

    #[test]
    fn alert_slot_leaves_the_wake_to_the_handle() -> Result<(), Box<dyn std::error::Error>> {
        let slot = AlertSlot::default();
        // Connected like `spawn` connects it, the slot stays silent:
        // `Handle::alert_result` wakes JS.
        let receiver = connect(&slot)?;
        slot.reserve(AlertRequestId::FIRST, 1)?;
        slot.complete(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 }))?;
        assert_eq!(wakes(&receiver), 0);
        assert!(slot.ready()?);
        Ok(())
    }

    #[test]
    fn clipboard_slot_wakes_once_per_accepted_completion() -> Result<(), Box<dyn std::error::Error>>
    {
        let slot = ClipboardSlot::default();
        let receiver = connect(&slot)?;
        let first = ClipboardRequestId::FIRST;
        let stale = first.next().ok_or("identity exhausted")?;
        slot.reserve(first, true)?;
        assert!(
            slot.complete(stale, Ok(ClipboardResult::String(String::new())))
                .is_err()
        );
        assert!(slot.complete(first, Ok(ClipboardResult::Written)).is_err());
        assert_eq!(wakes(&receiver), 0);
        slot.complete(first, Err(HostApiError::Unavailable))?;
        assert_eq!(wakes(&receiver), 1);
        assert!(
            slot.complete(first, Err(HostApiError::Unavailable))
                .is_err()
        );
        assert_eq!(wakes(&receiver), 0);
        Ok(())
    }

    #[test]
    fn link_slot_wakes_once_per_accepted_completion() -> Result<(), Box<dyn std::error::Error>> {
        let slot = LinkSlot::default();
        let receiver = connect(&slot)?;
        let first = LinkRequestId::FIRST;
        let stale = first.next().ok_or("identity exhausted")?;
        slot.reserve(first, LinkOperation::OpenUrl)?;
        assert!(slot.complete(stale, Ok(LinkResult::Opened)).is_err());
        assert!(slot.complete(first, Ok(LinkResult::CanOpen(true))).is_err());
        assert_eq!(wakes(&receiver), 0);
        slot.complete(first, Ok(LinkResult::Opened))?;
        assert_eq!(wakes(&receiver), 1);
        assert!(slot.complete(first, Ok(LinkResult::Opened)).is_err());
        assert_eq!(wakes(&receiver), 0);
        Ok(())
    }

    #[test]
    fn alert_button_past_the_count_is_stored_as_invalid_button()
    -> Result<(), Box<dyn std::error::Error>> {
        let slot = AlertSlot::default();
        let first = AlertRequestId::FIRST;
        let next = first.next().ok_or("identity exhausted")?;
        slot.reserve(first, 2)?;
        slot.complete(first, Ok(AlertResult::Button { index: 2 }))?;
        assert_eq!(slot.take()?, Some(Err(AlertServiceError::InvalidButton)));
        slot.reserve(next, 2)?;
        slot.complete(next, Ok(AlertResult::Button { index: 1 }))?;
        assert_eq!(slot.take()?, Some(Ok(AlertResult::Button { index: 1 })));
        Ok(())
    }

    #[test]
    fn link_refusal_leaves_the_reservation_pending() -> Result<(), Box<dyn std::error::Error>> {
        let slot = LinkSlot::default();
        let first = LinkRequestId::FIRST;
        slot.reserve(first, LinkOperation::CanOpenUrl)?;
        assert!(matches!(
            slot.complete(first, Ok(LinkResult::Opened)),
            Err(Error::HostApiReply(HostApiReplyError::Kind))
        ));
        assert!(slot.take()?.is_none());
        slot.complete(first, Ok(LinkResult::CanOpen(false)))?;
        assert_eq!(slot.take()?, Some(Ok(LinkResult::CanOpen(false))));
        Ok(())
    }

    #[test]
    fn reply_debug_names_the_public_endpoint() {
        let clipboard = ClipboardReply {
            slot: Arc::default(),
            id: ClipboardRequestId::FIRST,
        };
        let link = LinkReply {
            slot: Arc::default(),
            id: LinkRequestId::FIRST,
        };
        assert_eq!(
            format!("{clipboard:?}"),
            format!(
                "ClipboardReply {{ id: {:?}, .. }}",
                ClipboardRequestId::FIRST
            )
        );
        assert_eq!(
            format!("{link:?}"),
            format!("LinkReply {{ id: {:?}, .. }}", LinkRequestId::FIRST)
        );
        assert!(format!("{link:#?}").starts_with("LinkReply {\n    id: LinkRequestId("));
    }
}
