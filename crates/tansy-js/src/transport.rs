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

struct PendingAlert {
    id: tansy_core::AlertRequestId,
    buttons: usize,
    result: Option<Result<tansy_core::AlertResult, tansy_core::AlertServiceError>>,
}

#[derive(Default)]
pub(super) struct AlertSlot(Mutex<Option<PendingAlert>>);

impl AlertSlot {
    pub(super) fn reserve(
        &self,
        id: tansy_core::AlertRequestId,
        buttons: usize,
    ) -> Result<(), Error> {
        let mut slot = self.0.lock().map_err(|_| Error::Thread)?;
        debug_assert!(slot.is_none(), "JS admission owns the single reservation");
        *slot = Some(PendingAlert {
            id,
            buttons,
            result: None,
        });
        Ok(())
    }

    pub(super) fn complete(
        &self,
        id: tansy_core::AlertRequestId,
        mut result: Result<tansy_core::AlertResult, tansy_core::AlertServiceError>,
    ) -> Result<(), Error> {
        let mut slot = self.0.lock().map_err(|_| Error::Thread)?;
        let pending = slot
            .as_mut()
            .filter(|pending| pending.id == id && pending.result.is_none())
            .ok_or(tansy_core::AlertReplyError)?;
        if let Ok(tansy_core::AlertResult::Button { index }) = result
            && index >= pending.buttons
        {
            result = Err(tansy_core::AlertServiceError::InvalidButton);
        }
        pending.result = Some(result);
        Ok(())
    }

    pub(super) fn take(
        &self,
    ) -> Result<Option<Result<tansy_core::AlertResult, tansy_core::AlertServiceError>>, Error> {
        let mut slot = self.0.lock().map_err(|_| Error::Thread)?;
        let result = match slot.as_mut() {
            Some(pending) => pending.result.take(),
            None => None,
        };
        if result.is_some() {
            *slot = None;
        }
        Ok(result)
    }

    fn ready(&self) -> Result<bool, Error> {
        Ok(self
            .0
            .lock()
            .map_err(|_| Error::Thread)?
            .as_ref()
            .is_some_and(|pending| pending.result.is_some()))
    }

    pub(super) fn clear(&self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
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
    *inbox.clipboard.wake.lock().map_err(|_| Error::Thread)? = Some(sender.clone());
    *inbox.linking.wake.lock().map_err(|_| Error::Thread)? = Some(sender.clone());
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
            #[allow(clippy::panic)]
            {
                panic!("test poison");
            }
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

struct PendingClipboard {
    id: tansy_core::ClipboardRequestId,
    operation: bool,
    result: Option<Result<tansy_core::ClipboardResult, tansy_core::HostApiError>>,
}

#[derive(Default)]
pub(super) struct ClipboardSlot {
    pending: Mutex<Option<PendingClipboard>>,
    wake: Mutex<Option<SyncSender<Message>>>,
}

impl ClipboardSlot {
    pub(super) fn reserve(
        &self,
        id: tansy_core::ClipboardRequestId,
        operation: bool,
    ) -> Result<(), Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        debug_assert!(held.is_none(), "admission owns the single reservation");
        *held = Some(PendingClipboard {
            id,
            operation,
            result: None,
        });
        Ok(())
    }

    pub(super) fn complete(
        &self,
        id: tansy_core::ClipboardRequestId,
        result: Result<tansy_core::ClipboardResult, tansy_core::HostApiError>,
    ) -> Result<(), Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        let pending = held
            .as_mut()
            .filter(|pending| pending.id == id && pending.result.is_none())
            .ok_or(tansy_core::HostApiReplyError::Token)?;
        if let Ok(result) = &result {
            match (result, pending.operation) {
                (tansy_core::ClipboardResult::Written, false) => Ok(()),
                (tansy_core::ClipboardResult::String(text), true)
                    if text.len() <= tansy_core::MAX_CLIPBOARD_BYTES =>
                {
                    Ok(())
                }
                (tansy_core::ClipboardResult::String(_), true) => {
                    Err(tansy_core::HostApiReplyError::TooLarge)
                }
                _ => Err(tansy_core::HostApiReplyError::Kind),
            }?;
        }
        pending.result = Some(result);
        drop(held);
        if let Some(sender) = self.wake.lock().map_err(|_| Error::Thread)?.as_ref() {
            let _ = sender.try_send(Message::Wake);
        }
        Ok(())
    }

    pub(super) fn take(
        &self,
    ) -> Result<Option<Result<tansy_core::ClipboardResult, tansy_core::HostApiError>>, Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        let result = held.as_mut().and_then(|pending| pending.result.take());
        if result.is_some() {
            *held = None;
        }
        Ok(result)
    }

    fn ready(&self) -> Result<bool, Error> {
        Ok(self
            .pending
            .lock()
            .map_err(|_| Error::Thread)?
            .as_ref()
            .is_some_and(|pending| pending.result.is_some()))
    }

    pub(super) fn clear(&self) {
        if let Ok(mut held) = self.pending.lock() {
            *held = None;
        }
    }
}

/// Reliable completion endpoint for one admitted clipboard request.
/// Retaining an endpoint does not retain a JS resolver or permit another request.
#[derive(Clone)]
pub struct ClipboardReply {
    pub(super) slot: Arc<ClipboardSlot>,
    pub(super) id: tansy_core::ClipboardRequestId,
}

impl std::fmt::Debug for ClipboardReply {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClipboardReply")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl ClipboardReply {
    /// Stores a validated completion without blocking on JS or event queue capacity.
    ///
    /// # Errors
    /// Returns a typed host reply error for stale, duplicate, oversized or wrong-kind results,
    /// or Thread if an unexpected Rust failure poisoned transport storage.
    pub fn complete(
        &self,
        result: Result<tansy_core::ClipboardResult, tansy_core::HostApiError>,
    ) -> Result<(), Error> {
        self.slot.complete(self.id, result)
    }
}

struct PendingLink {
    id: tansy_core::LinkRequestId,
    operation: tansy_core::LinkOperation,
    result: Option<Result<tansy_core::LinkResult, tansy_core::HostApiError>>,
}

#[derive(Default)]
pub(super) struct LinkSlot {
    pending: Mutex<Option<PendingLink>>,
    wake: Mutex<Option<SyncSender<Message>>>,
}

impl LinkSlot {
    pub(super) fn reserve(
        &self,
        id: tansy_core::LinkRequestId,
        operation: tansy_core::LinkOperation,
    ) -> Result<(), Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        debug_assert!(held.is_none(), "admission owns the single reservation");
        *held = Some(PendingLink {
            id,
            operation,
            result: None,
        });
        Ok(())
    }

    pub(super) fn complete(
        &self,
        id: tansy_core::LinkRequestId,
        result: Result<tansy_core::LinkResult, tansy_core::HostApiError>,
    ) -> Result<(), Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        let pending = held
            .as_mut()
            .filter(|pending| pending.id == id && pending.result.is_none())
            .ok_or(tansy_core::HostApiReplyError::Token)?;
        if let Ok(result) = &result {
            result.validate(pending.operation)?;
        }
        pending.result = Some(result);
        drop(held);
        if let Some(sender) = self.wake.lock().map_err(|_| Error::Thread)?.as_ref() {
            let _ = sender.try_send(Message::Wake);
        }
        Ok(())
    }

    pub(super) fn take(
        &self,
    ) -> Result<Option<Result<tansy_core::LinkResult, tansy_core::HostApiError>>, Error> {
        let mut held = self.pending.lock().map_err(|_| Error::Thread)?;
        let result = held.as_mut().and_then(|pending| pending.result.take());
        if result.is_some() {
            *held = None;
        }
        Ok(result)
    }

    fn ready(&self) -> Result<bool, Error> {
        Ok(self
            .pending
            .lock()
            .map_err(|_| Error::Thread)?
            .as_ref()
            .is_some_and(|pending| pending.result.is_some()))
    }

    pub(super) fn clear(&self) {
        if let Ok(mut held) = self.pending.lock() {
            *held = None;
        }
    }
}

/// Reliable completion endpoint for one admitted linking request.
/// Retaining an endpoint does not retain a JS resolver or permit another request.
#[derive(Clone)]
pub struct LinkReply {
    pub(super) slot: Arc<LinkSlot>,
    pub(super) id: tansy_core::LinkRequestId,
}

impl std::fmt::Debug for LinkReply {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LinkReply")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl LinkReply {
    /// Stores a validated completion without blocking on JS or event queue capacity.
    ///
    /// # Errors
    /// Returns a typed host reply error for stale, duplicate, oversized or wrong-kind results,
    /// or Thread if an unexpected Rust failure poisoned transport storage.
    pub fn complete(
        &self,
        result: Result<tansy_core::LinkResult, tansy_core::HostApiError>,
    ) -> Result<(), Error> {
        self.slot.complete(self.id, result)
    }
}
