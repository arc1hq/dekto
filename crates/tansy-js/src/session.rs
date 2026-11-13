use crate::properties::define_own;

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
    clipboard_slot: Arc<super::transport::ClipboardSlot>,
    linking_slot: Arc<super::transport::LinkSlot>,
    clipboard_resolvers: AlertResolversSlot,
    linking_resolvers: AlertResolversSlot,
    next_clipboard: super::Cell<Option<tansy_core::ClipboardRequestId>>,
    next_link: super::Cell<Option<tansy_core::LinkRequestId>>,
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
            clipboard_slot: Arc::default(),
            linking_slot: Arc::default(),
            clipboard_resolvers: AlertResolversSlot::default(),
            linking_resolvers: AlertResolversSlot::default(),
            next_clipboard: super::Cell::new(Some(tansy_core::ClipboardRequestId::FIRST)),
            next_link: super::Cell::new(Some(tansy_core::LinkRequestId::FIRST)),
            alert_resolvers: AlertResolversSlot::default(),
            next_alert: super::Cell::new(Some(tansy_core::AlertRequestId::FIRST)),
            phase: RefCell::new(Phase::Awaiting),
            memory_bytes,
            interrupt,
            reserve,
        }
    }
    pub(super) fn with_services(
        mut self,
        clipboard: Arc<super::transport::ClipboardSlot>,
        linking: Arc<super::transport::LinkSlot>,
    ) -> Self {
        self.clipboard_slot = clipboard;
        self.linking_slot = linking;
        self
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
        self.clear_services();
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
            self.clear_services();
            *self.phase.borrow_mut() = Phase::Stopped {
                reason,
                fatal: Some(fatal),
            };
        }
    }
}

impl Session {
    pub(super) fn clear_services(&self) {
        self.clipboard_resolvers.clear();
        self.linking_resolvers.clear();
        self.clipboard_slot.clear();
        self.linking_slot.clear();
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
                    _ => state.clear_services(),
                }
                assert!(!state.alert_resolvers.pending());
                assert!(slot.take()?.is_none());
                // The old token can no longer retain a reply after any exit.
                assert!(slot.reserve(AlertRequestId::FIRST, 1).is_ok());
                state.clear_services();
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
            state.clear_services();
            Ok(())
        })?;
        Ok(())
    }
}

/// Captured before bundle evaluation so proxy checks and string preflight use trusted intrinsics.
pub(super) struct ServiceKeys {
    array: super::Persistent<super::Function<'static>>,
    length: super::Persistent<super::Function<'static>>,
    well_formed: super::Persistent<super::Function<'static>>,
    root: super::Persistent<rquickjs::Atom<'static>>,
    op: super::Persistent<rquickjs::Atom<'static>>,
    text: super::Persistent<rquickjs::Atom<'static>>,
    url: super::Persistent<rquickjs::Atom<'static>>,
}

impl ServiceKeys {
    pub(super) fn new(ctx: &Ctx<'_>) -> rquickjs::Result<Self> {
        Ok(Self {
            array: super::Persistent::save(ctx, ctx.eval::<super::Function, _>("Array.isArray")?),
            // `length` of a string primitive is an own, non-writable property that no
            // bundle can redefine, and reading it copies nothing.
            length: super::Persistent::save(
                ctx,
                ctx.eval::<super::Function, _>("(value) => value.length")?,
            ),
            well_formed: super::Persistent::save(
                ctx,
                ctx.eval::<super::Function, _>(
                    "Function.prototype.call.bind(String.prototype.isWellFormed)",
                )?,
            ),
            root: super::Persistent::save(ctx, rquickjs::Atom::from_str(ctx.clone(), "root")?),
            op: super::Persistent::save(ctx, rquickjs::Atom::from_str(ctx.clone(), "op")?),
            text: super::Persistent::save(ctx, rquickjs::Atom::from_str(ctx.clone(), "text")?),
            url: super::Persistent::save(ctx, rquickjs::Atom::from_str(ctx.clone(), "url")?),
        })
    }
}

fn service_error<'js>(
    ctx: &Ctx<'js>,
    error: tansy_core::HostApiError,
) -> rquickjs::Result<Value<'js>> {
    let message = error.to_string();
    let exception = Exception::from_message(ctx.clone(), &message)?;
    define_own(exception.as_object(), "message", message)?;
    define_own(exception.as_object(), "code", error.code())?;
    Ok(exception.into_value())
}

fn throw_service(ctx: &Ctx<'_>, error: tansy_core::HostApiError) -> rquickjs::Error {
    match service_error(ctx, error) {
        Ok(value) => ctx.throw(value),
        Err(error) => error,
    }
}

fn service_string(
    value: Value<'_>,
    cap: usize,
    keys: &ServiceKeys,
) -> Result<String, tansy_core::HostApiError> {
    use tansy_core::HostApiError;
    let string = value.into_string().ok_or(HostApiError::InvalidArgument)?;
    // Every UTF-16 code unit needs at least one UTF-8 byte, so a string with more code
    // units than the byte cap is oversized before any conversion. Converting first would
    // copy up to three bytes per unit into the JS heap, and an oversized wide string can
    // exhaust it and stop the session instead of rejecting `too_large`.
    let units: u32 = keys
        .length
        .clone()
        .restore(string.ctx())
        .and_then(|function| function.call((string.clone(),)))
        .map_err(|_| HostApiError::InvalidArgument)?;
    if usize::try_from(units).map_or(true, |units| units > cap) {
        return Err(HostApiError::TooLarge);
    }
    let valid: bool = keys
        .well_formed
        .clone()
        .restore(string.ctx())
        .and_then(|function| function.call((string.clone(),)))
        .map_err(|_| HostApiError::InvalidArgument)?;
    if !valid {
        return Err(HostApiError::InvalidArgument);
    }
    // At most three bytes per code unit: the copy is bounded by three times the cap.
    let text = string
        .to_string()
        .map_err(|_| HostApiError::InvalidArgument)?;
    if text.len() > cap {
        return Err(HostApiError::TooLarge);
    }
    Ok(text)
}

enum ServiceRequest {
    Clipboard(tansy_core::ClipboardRequest),
    Link(tansy_core::LinkRequest),
}

fn service_decode(
    value: Value<'_>,
    clipboard: bool,
    roots: &[tansy_core::NodeId],
    keys: &ServiceKeys,
) -> Result<ServiceRequest, tansy_core::HostApiError> {
    use tansy_core::{ClipboardOperation, HostApiError, LinkOperation};
    let invalid = || HostApiError::InvalidArgument;
    let is_array: bool = keys
        .array
        .clone()
        .restore(value.ctx())
        .and_then(|function| function.call((value.clone(),)))
        .map_err(|_| invalid())?;
    if is_array || value.is_function() {
        return Err(invalid());
    }
    let object = value.into_object().ok_or_else(invalid)?;
    let mut present = 0_u8;
    for key in object.own_keys::<rquickjs::Atom>(rquickjs::Filter::new().string().symbol()) {
        let key = super::Persistent::save(object.ctx(), key.map_err(|_| invalid())?);
        let bit = if key == keys.root {
            1
        } else if key == keys.op {
            2
        } else if (clipboard && key == keys.text) || (!clipboard && key == keys.url) {
            4
        } else {
            return Err(invalid());
        };
        present |= bit;
    }
    if present & 3 != 3 || (!clipboard && present != 7) {
        return Err(invalid());
    }
    let root: Value = object.get("root").map_err(|_| invalid())?;
    let number = root.as_number().ok_or(HostApiError::InvalidRoot)?;
    if !number.is_finite() || number.fract() != 0.0 || !(0.0..65536.0).contains(&number) {
        return Err(HostApiError::InvalidRoot);
    }
    // The finite integral native-root range is exactly representable.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let root = tansy_core::NodeId::new(number as u64).map_err(|_| HostApiError::InvalidRoot)?;
    tansy_core::validate_host_root(root, roots)?;
    let op = service_string(object.get("op").map_err(|_| invalid())?, 16, keys)?;
    if clipboard {
        let operation = match op.as_str() {
            "get_string" if present == 3 => ClipboardOperation::GetString,
            "set_string" if present == 7 => ClipboardOperation::SetString {
                text: service_string(
                    object.get("text").map_err(|_| invalid())?,
                    tansy_core::MAX_CLIPBOARD_BYTES,
                    keys,
                )?,
            },
            _ => return Err(invalid()),
        };
        Ok(ServiceRequest::Clipboard(tansy_core::ClipboardRequest {
            root,
            operation,
        }))
    } else {
        if present != 7 {
            return Err(invalid());
        }
        let op = match op.as_str() {
            "open_url" => LinkOperation::OpenUrl,
            "can_open_url" => LinkOperation::CanOpenUrl,
            _ => return Err(invalid()),
        };
        let url = service_string(
            object.get("url").map_err(|_| invalid())?,
            tansy_core::MAX_URL_BYTES,
            keys,
        )?;
        tansy_core::validate_url(&url)?;
        Ok(ServiceRequest::Link(tansy_core::LinkRequest {
            root,
            op,
            url,
        }))
    }
}

impl Session {
    pub(super) fn service<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        clipboard: bool,
        roots: &[tansy_core::NodeId],
        sink: &dyn Fn(Output),
        keys: &ServiceKeys,
    ) -> rquickjs::Result<rquickjs::Promise<'js>> {
        use tansy_core::HostApiError;
        let resolvers = if clipboard {
            &self.clipboard_resolvers
        } else {
            &self.linking_resolvers
        };
        let error = match &*self.phase.borrow() {
            Phase::Awaiting => Some(HostApiError::NotReady),
            Phase::Decoding | Phase::Acknowledging => Some(HostApiError::Reentrant),
            Phase::Stopped { .. } => Some(HostApiError::Stopped),
            Phase::Running if self.interrupt.load(Ordering::Acquire) => Some(HostApiError::Stopped),
            Phase::Running if resolvers.pending() => Some(HostApiError::Busy),
            Phase::Running if roots.len() != 1 => Some(HostApiError::InvalidRoot),
            Phase::Running => None,
        };
        if let Some(error) = error {
            return Err(throw_service(ctx, error));
        }
        if (clipboard && self.next_clipboard.get().is_none())
            || (!clipboard && self.next_link.get().is_none())
        {
            return Err(throw_service(ctx, HostApiError::TokenExhausted));
        }
        *self.phase.borrow_mut() = Phase::Decoding;
        let decoded = service_decode(value, clipboard, roots, keys);
        if let Err(error) = decoded {
            let pending = ctx.catch();
            if pending.is_uncatchable_error() || (out_of_memory(ctx, &pending) && self.exhaust()) {
                return Err(ctx.throw(pending));
            }
            if !self.stopped() {
                *self.phase.borrow_mut() = Phase::Running;
            }
            return Err(throw_service(ctx, error));
        }
        if self.stopped() || self.interrupt.load(Ordering::Acquire) {
            return Err(throw_service(ctx, HostApiError::Stopped));
        }
        *self.phase.borrow_mut() = Phase::Running;
        let (promise, resolve, reject) = rquickjs::Promise::new(ctx)?;
        let output = match decoded {
            Ok(ServiceRequest::Clipboard(request)) => {
                let id = self
                    .next_clipboard
                    .get()
                    .ok_or_else(|| throw_service(ctx, HostApiError::TokenExhausted))?;
                self.clipboard_slot
                    .reserve(
                        id,
                        matches!(request.operation, tansy_core::ClipboardOperation::GetString),
                    )
                    .map_err(|_| throw_service(ctx, HostApiError::Submission))?;
                self.next_clipboard.set(id.next());
                Output::ClipboardRequest {
                    command: tansy_core::ClipboardCommand { id, request },
                    reply: super::transport::ClipboardReply {
                        slot: self.clipboard_slot.clone(),
                        id,
                    },
                }
            }
            Ok(ServiceRequest::Link(request)) => {
                let id = self
                    .next_link
                    .get()
                    .ok_or_else(|| throw_service(ctx, HostApiError::TokenExhausted))?;
                self.linking_slot
                    .reserve(id, request.op)
                    .map_err(|_| throw_service(ctx, HostApiError::Submission))?;
                self.next_link.set(id.next());
                Output::LinkRequest {
                    command: tansy_core::LinkCommand { id, request },
                    reply: super::transport::LinkReply {
                        slot: self.linking_slot.clone(),
                        id,
                    },
                }
            }
            Err(error) => return Err(throw_service(ctx, error)),
        };
        resolvers.insert(AlertResolvers {
            resolve: super::Persistent::save(ctx, resolve),
            reject: super::Persistent::save(ctx, reject),
        });
        sink(output);
        Ok(promise)
    }

    pub(super) fn complete_clipboard(
        &self,
        ctx: &Ctx<'_>,
        result: Result<tansy_core::ClipboardResult, tansy_core::HostApiError>,
    ) -> rquickjs::Result<()> {
        self.complete_service(
            ctx,
            &self.clipboard_resolvers,
            result.map(|result| match result {
                tansy_core::ClipboardResult::String(text) => {
                    rquickjs::String::from_str(ctx.clone(), &text).map(rquickjs::String::into_value)
                }
                tansy_core::ClipboardResult::Written => Ok(Value::new_undefined(ctx.clone())),
            }),
        )
    }

    pub(super) fn complete_link(
        &self,
        ctx: &Ctx<'_>,
        result: Result<tansy_core::LinkResult, tansy_core::HostApiError>,
    ) -> rquickjs::Result<()> {
        self.complete_service(
            ctx,
            &self.linking_resolvers,
            result.map(|result| {
                Ok(match result {
                    tansy_core::LinkResult::Opened => Value::new_undefined(ctx.clone()),
                    tansy_core::LinkResult::CanOpen(value) => Value::new_bool(ctx.clone(), value),
                })
            }),
        )
    }

    fn complete_service<'js>(
        &self,
        ctx: &Ctx<'js>,
        slot: &AlertResolversSlot,
        result: Result<rquickjs::Result<Value<'js>>, tansy_core::HostApiError>,
    ) -> rquickjs::Result<()> {
        let resolvers = slot.consume();
        let (success, built) = match result {
            Ok(value) => (true, value),
            Err(error) => (false, service_error(ctx, error)),
        };
        let (settle, value) = match built {
            Ok(value) if success => (resolvers.resolve, value),
            Ok(value) => (resolvers.reject, value),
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

#[cfg(test)]
mod service_tests {
    use super::*;

    /// A wide string that fits the production heap but whose UTF-8 copy would not must
    /// reject `too_large` without converting, and leave the session running.
    #[test]
    fn oversized_wide_text_rejects_too_large_before_any_copy()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = super::super::Runtime::new()?;
        let limits = super::super::Limits::default();
        runtime.set_memory_limit(limits.memory_bytes);
        let context = super::super::Context::full(&runtime)?;
        let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
        let _guard = super::super::ReserveGuard(&reserve);
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let state = Session::new(
                limits.memory_bytes,
                Arc::default(),
                reserve.clone(),
                Arc::default(),
            );
            *state.phase.borrow_mut() = Phase::Running;
            let keys = ServiceKeys::new(&ctx)?;
            let roots = [tansy_core::NodeId::new(0)?];
            // 27,000,000 CJK code units: a 54 MB string whose UTF-8 copy needs 81 MB more.
            for (text, expected) in [
                ("'\\u4e00'.repeat(27000000)", "too_large"),
                // Within the unit bound but over the byte cap: the exact check still runs.
                ("'\\u4e00'.repeat(349526)", "too_large"),
                ("'\\ud800'", "invalid_argument"),
            ] {
                let request =
                    ctx.eval::<Value, _>(format!("({{root:0, op:'set_string', text:{text}}})"))?;
                let result = state.service(&ctx, request, true, &roots, &|_| {}, &keys);
                assert!(result.is_err());
                let thrown = ctx.catch();
                let code = thrown
                    .as_object()
                    .and_then(|object| object.get::<_, String>("code").ok());
                assert_eq!(code.as_deref(), Some(expected), "{text}");
                assert!(!state.stopped() && !state.exhausted(), "{text}");
                assert!(matches!(*state.phase.borrow(), Phase::Running), "{text}");
            }
            let sent = std::cell::Cell::new(0);
            let request =
                ctx.eval::<Value, _>("({root:0, op:'set_string', text:'\\u4e00'.repeat(349525)})")?;
            state.service(
                &ctx,
                request,
                true,
                &roots,
                &|output| {
                    if let Output::ClipboardRequest { command, .. } = output
                        && let tansy_core::ClipboardOperation::SetString { text } =
                            command.request.operation
                    {
                        sent.set(text.len());
                    }
                },
                &keys,
            )?;
            assert_eq!(sent.get(), 349_525 * 3);
            Ok(())
        })
    }

    #[test]
    fn service_token_exhaustion_precedes_payload_reads() -> Result<(), Box<dyn std::error::Error>> {
        let runtime = super::super::Runtime::new()?;
        let context = super::super::Context::full(&runtime)?;
        let limits = super::super::Limits::default();
        let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
        let _guard = super::super::ReserveGuard(&reserve);
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let state = Session::new(
                limits.memory_bytes,
                Arc::default(),
                reserve.clone(),
                Arc::default(),
            );
            *state.phase.borrow_mut() = Phase::Running;
            state.next_clipboard.set(None);
            state.next_link.set(None);
            let keys = ServiceKeys::new(&ctx)?;
            for clipboard in [true, false] {
                let payload =
                    ctx.eval("new Proxy({}, {ownKeys(){throw 'BAD'},get(){throw 'BAD'}})")?;
                assert!(
                    state
                        .service(
                            &ctx,
                            payload,
                            clipboard,
                            &[tansy_core::NodeId::new(0)?],
                            &|_| {},
                            &keys
                        )
                        .is_err()
                );
                let error = ctx.catch().into_object().ok_or("missing error")?;
                assert_eq!(error.get::<_, String>("code")?, "token_exhausted");
            }
            Ok(())
        })
    }

    #[test]
    fn all_service_stop_paths_clear_resolvers_and_reply_storage()
    -> Result<(), Box<dyn std::error::Error>> {
        let runtime = super::super::Runtime::new()?;
        let context = super::super::Context::full(&runtime)?;
        let limits = super::super::Limits::default();
        let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
        let _guard = super::super::ReserveGuard(&reserve);
        context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
            let keys = ServiceKeys::new(&ctx)?;
            for stop in 0..3 {
                let clipboard = Arc::new(super::super::transport::ClipboardSlot::default());
                let linking = Arc::new(super::super::transport::LinkSlot::default());
                let state = Session::new(
                    limits.memory_bytes,
                    Arc::default(),
                    reserve.clone(),
                    Arc::default(),
                )
                .with_services(clipboard.clone(), linking.clone());
                *state.phase.borrow_mut() = Phase::Running;
                let roots = [tansy_core::NodeId::new(0)?];
                let get = state.service(
                    &ctx,
                    ctx.eval("({root:0,op:'get_string'})")?,
                    true,
                    &roots,
                    &|_| {},
                    &keys,
                )?;
                let open = state.service(
                    &ctx,
                    ctx.eval("({root:0,op:'open_url',url:'https://h'})")?,
                    false,
                    &roots,
                    &|_| {},
                    &keys,
                )?;
                clipboard.complete(
                    tansy_core::ClipboardRequestId::FIRST,
                    Err(tansy_core::HostApiError::Unavailable),
                )?;
                linking.complete(
                    tansy_core::LinkRequestId::FIRST,
                    Err(tansy_core::HostApiError::Unavailable),
                )?;
                match stop {
                    0 => state.stop(StopReason::Decode, encode::Fatal::Decode("test".into())),
                    1 => {
                        assert!(state.exhaust());
                    }
                    _ => state.clear_services(),
                }
                assert!(!state.clipboard_resolvers.pending());
                assert!(!state.linking_resolvers.pending());
                assert!(clipboard.take()?.is_none());
                assert!(linking.take()?.is_none());
                assert_eq!(get.state(), rquickjs::promise::PromiseState::Pending);
                assert_eq!(open.state(), rquickjs::promise::PromiseState::Pending);
            }
            Ok(())
        })
    }
}
