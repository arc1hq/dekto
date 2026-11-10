use super::{
    ApplyError, Arc, AtomicBool, Duration, Error, Event, Instant, JoinHandle, Mutex, Options,
    Ordering, Output, Rc, Receiver, StopReason, SyncSender, mpsc, run, thread,
};

pub(super) enum Message {
    #[cfg(test)]
    Apply(ApplyError),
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
pub(super) struct Inbox(Mutex<crate::log::EventLog>);

impl Inbox {
    pub(super) fn new(capacity: usize) -> Self {
        Self(Mutex::new(crate::log::EventLog::new(capacity)))
    }

    pub(super) fn post(&self, event: Event, sender: &SyncSender<Message>) -> Result<(), Error> {
        let wake = {
            let mut log = self.0.lock().map_err(|_| Error::Thread)?;
            log.post_ordered(event)?;
            log.take_idle()
        };
        if wake {
            // Full means a wake is already pending. Never nest the channel lock with the log.
            let _ = sender.try_send(Message::Wake);
        }
        Ok(())
    }

    pub(super) fn pop(&self) -> Result<Option<Event>, Error> {
        Ok(self.0.lock().map_err(|_| Error::Thread)?.pop())
    }

    pub(super) fn park(&self) -> Result<bool, Error> {
        Ok(self.0.lock().map_err(|_| Error::Thread)?.park())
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
    /// Queues a native event without waiting for JS execution.
    ///
    /// # Errors
    /// Returns `QueueFull` without queuing the event, `Stopped` after shutdown or a fatal,
    /// or `Thread` if an unexpected Rust failure poisoned the log mutex.
    pub fn event(&self, event: Event) -> Result<(), Error> {
        if self.shared.shutdown.load(Ordering::Acquire)
            || self.shared.fatal.accepted.load(Ordering::Acquire)
        {
            return Err(Error::Stopped);
        }
        self.shared.inbox.post(event, &self.shared.sender)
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
        self.shared.shutdown.store(true, Ordering::Release);
        let _ = self.shared.sender.try_send(Message::Wake);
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
    let (sender, receiver) = mpsc::sync_channel(WAKE_CAPACITY);
    let inbox = Arc::new(Inbox::new(options.limits.message_capacity));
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

    #[test]
    fn poisoned_log_returns_typed_errors() -> Result<(), Box<dyn std::error::Error>> {
        let inbox = Inbox::new(1);
        let poisoned = std::panic::catch_unwind(|| -> Result<(), Error> {
            let _guard = inbox.0.lock().map_err(|_| Error::Thread)?;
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
        Ok(())
    }
}
