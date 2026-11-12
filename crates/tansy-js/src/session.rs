use super::{
    Arc, AtomicBool, Ctx, Exception, Ordering, Output, Rc, RefCell, Reserve, StopReason, Value,
    decode, diagnostics::out_of_memory, encode,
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
struct AlertResolvers {
    resolve: super::Persistent<super::Function<'static>>,
    reject: super::Persistent<super::Function<'static>>,
}

// Admission inserts one pair, and only consuming a reliable result removes it.
// Keep this invariant local rather than translating a missing resolver into an
// unrelated engine error.
#[derive(Default)]
struct AlertResolversSlot(RefCell<Vec<AlertResolvers>>);

impl AlertResolversSlot {
    fn pending(&self) -> bool {
        !self.0.borrow().is_empty()
    }

    fn insert(&self, resolvers: AlertResolvers) {
        let mut held = self.0.borrow_mut();
        debug_assert!(
            held.is_empty(),
            "admission reserves exactly one resolver pair"
        );
        held.push(resolvers);
    }

    fn consume(&self) -> AlertResolvers {
        let mut held = self.0.borrow_mut();
        debug_assert_eq!(held.len(), 1, "each reliable result owns one resolver pair");
        // Only a reserved request can produce a reliable result. Admission cannot
        // insert another pair until this one is consumed, so index zero exists.
        held.remove(0)
    }

    fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

pub(super) struct Session {
    alert_slot: Arc<super::transport::AlertSlot>,
    alert_resolvers: AlertResolversSlot,
    next_alert: super::Cell<Option<tansy_core::AlertRequestId>>,

    phase: RefCell<Phase>,
    memory_bytes: usize,
    // The engine interrupt handler and the event loop both read this flag.
    interrupt: Arc<AtomicBool>,
    // The interrupt handler releases it; the session reads what releasing it revealed.
    reserve: Rc<Reserve>,
}
impl Session {
    pub(super) fn new(
        memory_bytes: usize,
        interrupt: Arc<AtomicBool>,
        reserve: Rc<Reserve>,
        alert_slot: Arc<super::transport::AlertSlot>,
    ) -> Self {
        Self {
            alert_slot,
            alert_resolvers: AlertResolversSlot::default(),
            next_alert: super::Cell::new(Some(tansy_core::AlertRequestId::FIRST)),
            phase: RefCell::new(Phase::Awaiting),
            memory_bytes,
            interrupt,
            reserve,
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
        self.clear_alert();
        *self.phase.borrow_mut() = Phase::Stopped {
            reason: StopReason::OutOfMemory {
                limit_bytes: self.memory_bytes,
            },
            fatal: None,
        };
        self.interrupt.store(true, Ordering::Release);
        true
    }
    /// Stops the session for heap exhaustion when `value`, the exception that ended a
    /// JS entry, is the engine's interrupt and the heap had no headroom left when it
    /// fired. This classifies a native stop of a bundle that swallowed every
    /// allocation failure. Returns false, changing nothing, otherwise.
    pub(super) fn exhaust_if_interrupted_full(&self, ctx: &Ctx<'_>, value: &Value<'_>) -> bool {
        value.is_uncatchable_error() && self.reserve.exhausted(ctx) && self.exhaust()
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
                // A getter that ran out of memory is heap exhaustion, not a bad batch, and
                // an interrupt must keep unwinding: a catchable TypeError would let the
                // bundle swallow it.
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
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
            self.clear_alert();
            *self.phase.borrow_mut() = Phase::Stopped {
                reason,
                fatal: Some(fatal),
            };
        }
    }
}

impl Session {
    pub(super) fn clear_alert(&self) {
        self.alert_resolvers.clear();
        self.alert_slot.clear();
    }

    pub(super) fn alert<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        roots: &[tansy_core::NodeId],
        sink: &dyn Fn(Output),
        keys: &decode::Keys,
    ) -> rquickjs::Result<rquickjs::Promise<'js>> {
        use tansy_core::AlertAdmissionError;
        let admission = if !matches!(*self.phase.borrow(), Phase::Running)
            || self.interrupt.load(Ordering::Acquire)
        {
            Some(AlertAdmissionError::NotRunning)
        } else if self.alert_resolvers.pending() {
            Some(AlertAdmissionError::Busy)
        } else if roots.len() != 1 {
            Some(AlertAdmissionError::RootCount)
        } else {
            None
        };
        if let Some(error) = admission {
            return Err(Exception::throw_message(ctx, &error.to_string()));
        }
        let request_id = self.next_alert.get().ok_or_else(|| {
            Exception::throw_message(ctx, &AlertAdmissionError::Exhausted.to_string())
        })?;
        *self.phase.borrow_mut() = Phase::Decoding;
        let request = decode::alert(value, keys, request_id);
        let request = match request {
            Ok(request) if !self.stopped() && !self.interrupt.load(Ordering::Acquire) => request,
            Ok(_) => {
                return Err(Exception::throw_message(
                    ctx,
                    "alert runtime stopped during decode",
                ));
            }
            Err(error) => {
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
                    return Err(ctx.throw(pending));
                }
                if !self.stopped() {
                    *self.phase.borrow_mut() = Phase::Running;
                }
                return Err(Exception::throw_type(ctx, &error.to_string()));
            }
        };
        *self.phase.borrow_mut() = Phase::Running;
        if roots.first() != Some(&request.root) || request.root.get() >= tansy_core::FIRST_NODE_ID {
            return Err(Exception::throw_type(
                ctx,
                &AlertAdmissionError::Root.to_string(),
            ));
        }
        let (promise, resolve, reject) = rquickjs::Promise::new(ctx)?;
        self.alert_slot
            .reserve(request_id, request.buttons.len())
            .map_err(|error| Exception::throw_message(ctx, &error.to_string()))?;
        self.alert_resolvers.insert(AlertResolvers {
            resolve: super::Persistent::save(ctx, resolve),
            reject: super::Persistent::save(ctx, reject),
        });
        self.next_alert.set(request_id.next());
        sink(Output::AlertRequest(request));
        Ok(promise)
    }

    pub(super) fn complete_alert(
        &self,
        ctx: &Ctx<'_>,
        result: Result<tansy_core::AlertResult, tansy_core::AlertServiceError>,
    ) -> rquickjs::Result<()> {
        // Release callback references before resolving, allowing the next alert in a reaction.
        let resolvers = self.alert_resolvers.consume();
        let (fulfils, built) = match result {
            Ok(result) => (true, alert_result(ctx, result)),
            Err(error) => (false, alert_error(ctx, error)),
        };
        let (settle, value) = match built {
            Ok(value) if fulfils => (resolvers.resolve, value),
            Ok(value) => (resolvers.reject, value),
            // The resolvers are already consumed, so returning this error would leave the
            // Promise pending forever. A catchable throw from script (an inherited `message`
            // setter on `Error.prototype`) rejects with the thrown value instead; only
            // termination and memory exhaustion keep unwinding.
            Err(rquickjs::Error::Exception) => {
                let pending = ctx.catch();
                if pending.is_uncatchable_error()
                    || (out_of_memory(ctx, &pending) && self.exhaust())
                {
                    return Err(ctx.throw(pending));
                }
                (resolvers.reject, pending)
            }
            Err(error) => return Err(error),
        };
        settle.restore(ctx)?.call((value,))
    }
}

/// Defines `key` as an own enumerable, writable and configurable data property, the shape an
/// object literal gives. Define semantics never consult the prototype chain, so an inherited
/// setter or proxy cannot run, throw, swallow the value or replace it.
fn define_own<'js, V: rquickjs::IntoJs<'js>>(
    object: &super::Object<'js>,
    key: &str,
    value: V,
) -> rquickjs::Result<()> {
    object.prop(
        key,
        rquickjs::object::Property::from(value)
            .writable()
            .enumerable()
            .configurable(),
    )
}

/// Builds the documented success value, `{kind:"button",index}` or
/// `{kind:"dismissed",reason}`, from own data properties only.
fn alert_result<'js>(
    ctx: &Ctx<'js>,
    result: tansy_core::AlertResult,
) -> rquickjs::Result<Value<'js>> {
    let value = super::Object::new(ctx.clone())?;
    match result {
        tansy_core::AlertResult::Button { index } => {
            define_own(&value, "kind", "button")?;
            define_own(&value, "index", index)?;
        }
        tansy_core::AlertResult::Dismissed { reason } => {
            define_own(&value, "kind", "dismissed")?;
            define_own(
                &value,
                "reason",
                match reason {
                    tansy_core::AlertDismissReason::WindowClosed => "window_closed",
                    tansy_core::AlertDismissReason::NativeCancelled => "native_cancelled",
                },
            )?;
        }
    }
    Ok(value.into_value())
}

/// Builds the documented rejection, an `Error` whose `message` and stable `code` are own data
/// properties.
///
/// rquickjs 0.14 offers no plain `Error` constructor without the `[[Set]]` of `message` inside
/// `Exception::from_message`, so an inherited `message` accessor still runs once. Redefining
/// `message` afterwards keeps a swallowing setter from changing the result; a throwing one is
/// handled by the caller, which rejects with the thrown value.
fn alert_error<'js>(
    ctx: &Ctx<'js>,
    error: tansy_core::AlertServiceError,
) -> rquickjs::Result<Value<'js>> {
    let message = error.to_string();
    let exception = Exception::from_message(ctx.clone(), &message)?;
    define_own(exception.as_object(), "message", message)?;
    define_own(exception.as_object(), "code", error.code())?;
    Ok(exception.into_value())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Context, Limits, Runtime};
    use tansy_core::{AlertRequestId, AlertResult, NodeId};

    #[test]
    fn every_stop_path_releases_resolvers_and_reserved_results()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        let limits = Limits::default();
        let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
        let _guard = crate::ReserveGuard(&reserve);
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = decode::Keys::new(&ctx)?;
            for stop in 0..3 {
                let slot = Arc::new(crate::transport::AlertSlot::default());
                let state = Session::new(
                    limits.memory_bytes,
                    Arc::default(),
                    reserve.clone(),
                    slot.clone(),
                );
                *state.phase.borrow_mut() = Phase::Running;
                let request =
                    ctx.eval("({root:0,title:'Title',buttons:[{text:'OK'}],level:'info'})")?;
                let promise = state.alert(&ctx, request, &[NodeId::new(0)?], &|_| {}, &keys)?;
                assert!(state.alert_resolvers.pending());
                match stop {
                    0 => state.stop(StopReason::Decode, encode::Fatal::Decode("test".into())),
                    1 => {
                        assert!(state.exhaust());
                    }
                    _ => state.clear_alert(),
                }
                assert!(!state.alert_resolvers.pending());
                assert!(slot.take()?.is_none());
                // The old token can no longer retain a reply after any exit.
                assert!(slot.reserve(AlertRequestId::FIRST, 1).is_ok());
                state.clear_alert();
                drop(promise);
            }
            Ok(())
        })?;
        Ok(())
    }

    #[test]
    fn resolvers_are_released_before_promise_reactions() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        let limits = Limits::default();
        let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
        let _guard = crate::ReserveGuard(&reserve);
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = decode::Keys::new(&ctx)?;
            let state = Session::new(
                limits.memory_bytes,
                Arc::default(),
                reserve.clone(),
                Arc::default(),
            );
            *state.phase.borrow_mut() = Phase::Running;
            let request =
                ctx.eval("({root:0,title:'Title',buttons:[{text:'OK'}],level:'info'})")?;
            let promise = state.alert(&ctx, request, &[NodeId::new(0)?], &|_| {}, &keys)?;
            state.complete_alert(&ctx, Ok(AlertResult::Button { index: 0 }))?;
            assert!(!state.alert_resolvers.pending());
            assert_eq!(promise.state(), rquickjs::promise::PromiseState::Resolved);
            state.clear_alert();
            Ok(())
        })?;
        Ok(())
    }
}
