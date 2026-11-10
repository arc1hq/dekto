use super::{Ctx, Exception, Output, RefCell, StopReason, Value, decode, encode};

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
    pub(super) phase: RefCell<Phase>,
}
impl Session {
    pub(super) fn stopped(&self) -> bool {
        matches!(*self.phase.borrow(), Phase::Stopped { .. })
    }
    pub(super) fn take_fatal(&self) -> Option<encode::Fatal> {
        match &mut *self.phase.borrow_mut() {
            Phase::Stopped { fatal, .. } => fatal.take(),
            _ => None,
        }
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
                let _ = ctx.catch();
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
