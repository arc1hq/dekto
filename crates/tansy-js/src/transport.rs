use super::{
    ApplyError, Arc, AtomicBool, Duration, Error, Event, Instant, JoinHandle, Mutex, Options,
    Ordering, Output, Rc, Receiver, StopReason, SyncSender, TrySendError, mpsc, run, thread,
};

pub(super) enum Message {
    Event(Event),
    #[cfg(test)]
    Apply(ApplyError),
    Wake,
}

pub(super) struct FatalSlot {
    sender: SyncSender<ApplyError>,
    accepted: AtomicBool,
}

struct Shared {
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
    /// Queues a native event without blocking.
    ///
    /// # Errors
    /// Returns `QueueFull` without queuing the event, or Stopped after shutdown.
    pub fn event(&self, event: Event) -> Result<(), Error> {
        self.send(Message::Event(event))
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

    fn send(&self, message: Message) -> Result<(), Error> {
        if self.shared.shutdown.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        if self.shared.fatal.accepted.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        self.shared
            .sender
            .try_send(message)
            .map_err(|error| match error {
                TrySendError::Full(_) => Error::QueueFull,
                TrySendError::Disconnected(_) => Error::Stopped,
            })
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
    let (sender, receiver) = mpsc::sync_channel(options.limits.message_capacity);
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
            );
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
