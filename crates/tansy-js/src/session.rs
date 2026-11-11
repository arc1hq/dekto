use super::{
    Arc, AtomicBool, Ctx, Exception, Ordering, Output, RefCell, StopReason, Value, decode,
    diagnostics::out_of_memory, encode,
};

pub(super) enum Phase {
    Awaiting,
    Acknowledging,
    Running,
    Decoding,
    Stopped {
        reason: StopReason,
        fatal: Option<encode::Fatal>,
    },
}
pub(super) struct Session {
    phase: RefCell<Phase>,
    memory_bytes: usize,
    // The engine interrupt handler and the event loop both read this flag.
    interrupt: Arc<AtomicBool>,
}
impl Session {
    pub(super) fn new(memory_bytes: usize, interrupt: Arc<AtomicBool>) -> Self {
        Self {
            phase: RefCell::new(Phase::Awaiting),
            memory_bytes,
            interrupt,
        }
    }
    pub(super) fn stopped(&self) -> bool {
        matches!(*self.phase.borrow(), Phase::Stopped { .. })
    }
    pub(super) fn take_fatal(&self) -> Option<encode::Fatal> {
        match &mut *self.phase.borrow_mut() {
            Phase::Stopped { fatal, .. } => fatal.take(),
            _ => None,
        }
    }
    /// True once heap exhaustion stopped the session; nothing more is reported then,
    /// because every later exception is a consequence of the interrupt.
    pub(super) fn exhausted(&self) -> bool {
        matches!(
            *self.phase.borrow(),
            Phase::Stopped {
                reason: StopReason::OutOfMemory { .. },
                ..
            }
        )
    }
    /// Stops a running session for heap exhaustion and interrupts the engine, so a
    /// bundle that swallowed the failure cannot keep running. JS is not told: running
    /// its fatal handler would need the heap that just ran out. Returns false, changing
    /// nothing, when the session had already stopped for another reason.
    pub(super) fn exhaust(&self) -> bool {
        if self.stopped() {
            return false;
        }
        *self.phase.borrow_mut() = Phase::Stopped {
            reason: StopReason::OutOfMemory {
                limit_bytes: self.memory_bytes,
            },
            fatal: None,
        };
        self.interrupt.store(true, Ordering::Release);
        true
    }
    pub(super) fn reason(&self) -> StopReason {
        match &*self.phase.borrow() {
            Phase::Stopped { reason, .. } => reason.clone(),
            _ => StopReason::Shutdown,
        }
    }
}

impl Session {
    pub(super) fn acknowledge(
        &self,
        ctx: &Ctx<'_>,
        value: Value<'_>,
        expected: u32,
        sink: &dyn Fn(Output),
        keys: &decode::Keys,
    ) -> rquickjs::Result<()> {
        if !matches!(*self.phase.borrow(), Phase::Awaiting) {
            return Err(Exception::throw_message(
                ctx,
                "acknowledge must be called exactly once",
            ));
        }
        *self.phase.borrow_mut() = Phase::Acknowledging;
        let ack = decode::acknowledgement(value, keys);
        *self.phase.borrow_mut() = Phase::Awaiting;
        let ack = ack.map_err(|error| Exception::throw_type(ctx, &error.to_string()))?;
        if ack.version != expected {
            self.stop(
                StopReason::Version,
                encode::Fatal::Version {
                    expected,
                    actual: ack.version,
                },
            );
            return Err(Exception::throw_message(ctx, "protocol version mismatch"));
        }
        *self.phase.borrow_mut() = Phase::Running;
        sink(Output::Acknowledged(ack));
        Ok(())
    }

    pub(super) fn commit(
        &self,
        ctx: &Ctx<'_>,
        value: Value<'_>,
        sink: &dyn Fn(Output),
        keys: &decode::Keys,
    ) -> rquickjs::Result<()> {
        if !matches!(*self.phase.borrow(), Phase::Running) {
            return Err(Exception::throw_message(
                ctx,
                "commit requires running session and cannot re-enter decode",
            ));
        }
        *self.phase.borrow_mut() = Phase::Decoding;
        let batch = decode::batch(value, keys);
        *self.phase.borrow_mut() = Phase::Running;
        match batch {
            Ok(batch) => {
                sink(Output::Batch(batch));
                Ok(())
            }
            Err(error) => {
                // A getter that ran out of memory is heap exhaustion, not a bad batch.
                let pending = ctx.catch();
                if out_of_memory(ctx, &pending) && self.exhaust() {
                    return Err(ctx.throw(pending));
                }
                let message = error.to_string();
                self.stop(StopReason::Decode, encode::Fatal::Decode(message.clone()));
                Err(Exception::throw_type(ctx, &message))
            }
        }
    }

    pub(super) fn stop(&self, reason: StopReason, fatal: encode::Fatal) {
        if !self.stopped() {
            *self.phase.borrow_mut() = Phase::Stopped {
                reason,
                fatal: Some(fatal),
            };
        }
    }
}
