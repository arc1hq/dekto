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
/// The resolve and reject functions of one pending Promise that a host request
/// returned: an alert, a clipboard, linking or dialog request, a native module,
/// notification or file call, or an HTTP request.
struct PromiseResolvers {
    resolve: super::Persistent<super::Function<'static>>,
    reject: super::Persistent<super::Function<'static>>,
}

/// The resolvers of the one request a service allows in flight at a time (alert,
/// clipboard, linking, dialog). Admission inserts the pair, and only consuming a reliable
/// result removes it. Keep this invariant local rather than translating a missing
/// resolver into an unrelated engine error.
#[derive(Default)]
struct PendingResolvers(RefCell<Option<PromiseResolvers>>);

impl PendingResolvers {
    fn pending(&self) -> bool {
        self.0.borrow().is_some()
    }

    fn insert(&self, resolvers: PromiseResolvers) {
        let previous = self.0.borrow_mut().replace(resolvers);
        debug_assert!(
            previous.is_none(),
            "admission reserves exactly one resolver pair"
        );
    }

    fn consume(&self) -> PromiseResolvers {
        // Only a reserved request can produce a reliable result, and admission cannot
        // insert another pair until this one is consumed.
        let Some(resolvers) = self.0.borrow_mut().take() else {
            unreachable!("each reliable result owns the one reserved resolver pair")
        };
        resolvers
    }

    fn clear(&self) {
        self.0.borrow_mut().take();
    }
}

pub(super) struct Session {
    alert_slot: Arc<super::transport::AlertSlot>,
    alert_resolvers: PendingResolvers,
    clipboard_slot: Arc<super::transport::ClipboardSlot>,
    linking_slot: Arc<super::transport::LinkSlot>,
    clipboard_resolvers: PendingResolvers,
    linking_resolvers: PendingResolvers,
    next_clipboard: super::Cell<Option<dekto_core::ClipboardRequestId>>,
    next_link: super::Cell<Option<dekto_core::LinkRequestId>>,
    next_alert: super::Cell<Option<dekto_core::AlertRequestId>>,
    dialog_slot: Arc<super::transport::DialogSlot>,
    dialog_resolvers: PendingResolvers,
    next_dialog: super::Cell<Option<dekto_core::files::DialogRequestId>>,
    module_lane: Arc<crate::module::Lane>,
    module_resolvers: module_calls::CallResolvers<crate::module::CallId>,
    next_call: super::Cell<Option<crate::module::CallId>>,
    notification_replies: Arc<crate::notification::ReplyLane>,
    notification_responses: Arc<crate::notification::ResponseLane>,
    notification_resolvers: module_calls::CallResolvers<crate::notification::CallId>,
    next_notification: super::Cell<Option<crate::notification::CallId>>,
    file_replies: Arc<crate::files::ReplyLane>,
    file_resolvers: module_calls::CallResolvers<crate::files::CallId>,
    next_file: super::Cell<Option<crate::files::CallId>>,
    http: http_calls::HttpCalls,
    sockets: socket_calls::SocketCalls,
    refreshes: Arc<crate::refresh::RefreshSlot>,
    quits: Arc<crate::quit::QuitSlot>,
    quit_listener: quit::QuitListener,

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
            clipboard_resolvers: PendingResolvers::default(),
            linking_resolvers: PendingResolvers::default(),
            next_clipboard: super::Cell::new(Some(dekto_core::ClipboardRequestId::FIRST)),
            next_link: super::Cell::new(Some(dekto_core::LinkRequestId::FIRST)),
            alert_resolvers: PendingResolvers::default(),
            next_alert: super::Cell::new(Some(dekto_core::AlertRequestId::FIRST)),
            dialog_slot: Arc::default(),
            dialog_resolvers: PendingResolvers::default(),
            next_dialog: super::Cell::new(Some(dekto_core::files::DialogRequestId::FIRST)),
            module_lane: Arc::default(),
            module_resolvers: module_calls::CallResolvers::default(),
            next_call: super::Cell::new(Some(crate::module::CallId::FIRST)),
            notification_replies: Arc::default(),
            notification_responses: Arc::default(),
            notification_resolvers: module_calls::CallResolvers::default(),
            next_notification: super::Cell::new(Some(crate::notification::CallId::FIRST)),
            file_replies: Arc::default(),
            file_resolvers: module_calls::CallResolvers::default(),
            next_file: super::Cell::new(Some(crate::files::CallId::FIRST)),
            http: http_calls::HttpCalls::default(),
            sockets: socket_calls::SocketCalls::default(),
            refreshes: Arc::default(),
            quits: Arc::default(),
            quit_listener: quit::QuitListener::default(),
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

    /// Dialog replies arrive in `dialog`.
    pub(super) fn with_dialogs(mut self, dialog: Arc<super::transport::DialogSlot>) -> Self {
        self.dialog_slot = dialog;
        self
    }

    /// Native module replies arrive in `lane`.
    pub(super) fn with_modules(mut self, lane: Arc<crate::module::Lane>) -> Self {
        self.module_lane = lane;
        self
    }

    /// Notification replies arrive in `replies` and clicks in `responses`; the session
    /// closes both when it clears its services.
    pub(super) fn with_notifications(
        mut self,
        replies: Arc<crate::notification::ReplyLane>,
        responses: Arc<crate::notification::ResponseLane>,
    ) -> Self {
        self.notification_replies = replies;
        self.notification_responses = responses;
        self
    }

    /// Refresh scripts wait in `refreshes`, which the session closes when it clears its
    /// services.
    pub(super) fn with_refreshes(mut self, refreshes: Arc<crate::refresh::RefreshSlot>) -> Self {
        self.refreshes = refreshes;
        self
    }

    /// The quit question waits in `quits`, which the session closes when it clears its
    /// services.
    pub(super) fn with_quits(mut self, quits: Arc<crate::quit::QuitSlot>) -> Self {
        self.quits = quits;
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
                StopReason::Version {
                    expected,
                    actual: ack.version,
                },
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
        families: &dekto_core::FontFamilies,
    ) -> rquickjs::Result<()> {
        if !matches!(*self.phase.borrow(), Phase::Running) {
            return Err(Exception::throw_message(
                ctx,
                "commit requires running session and cannot re-enter decode",
            ));
        }
        *self.phase.borrow_mut() = Phase::Decoding;
        let batch = decode::batch(value, keys, families);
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
                // The bundle is told what any decode refusal tells it; the stop, which is
                // what a developer reads, says what the commit needed.
                let stopped = match error.too_many_ops() {
                    Some(count) => format!(
                        "one commit needs {count} native operations; native takes {}. Use a windowed List",
                        dekto_core::MAX_OPS
                    ),
                    None => message.clone(),
                };
                self.stop(
                    StopReason::Decode { message: stopped },
                    encode::Fatal::Decode(message.clone()),
                );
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
        self.dialog_resolvers.clear();
        self.dialog_slot.clear();
        self.module_resolvers.clear();
        self.module_lane.close();
        self.notification_resolvers.clear();
        self.notification_replies.close();
        self.notification_responses.close();
        self.file_resolvers.clear();
        self.file_replies.close();
        self.http.clear();
        self.sockets.clear();
        self.refreshes.close();
        self.quits.close();
    }

    pub(super) fn alert<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        roots: &[dekto_core::NodeId],
        sink: &dyn Fn(Output),
        keys: &decode::Keys,
    ) -> rquickjs::Result<rquickjs::Promise<'js>> {
        use dekto_core::AlertAdmissionError;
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
        if roots.first() != Some(&request.root) || request.root.get() >= dekto_core::FIRST_NODE_ID {
            return Err(Exception::throw_type(
                ctx,
                &AlertAdmissionError::Root.to_string(),
            ));
        }
        let (promise, resolve, reject) = rquickjs::Promise::new(ctx)?;
        self.alert_slot
            .reserve(request_id, request.buttons.len())
            .map_err(|error| Exception::throw_message(ctx, &error.to_string()))?;
        self.alert_resolvers.insert(PromiseResolvers {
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
        result: Result<dekto_core::AlertResult, dekto_core::AlertServiceError>,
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
    result: dekto_core::AlertResult,
) -> rquickjs::Result<Value<'js>> {
    let value = super::Object::new(ctx.clone())?;
    match result {
        dekto_core::AlertResult::Button { index } => {
            define_own(&value, "kind", "button")?;
            define_own(&value, "index", index)?;
        }
        dekto_core::AlertResult::Dismissed { reason } => {
            define_own(&value, "kind", "dismissed")?;
            define_own(
                &value,
                "reason",
                match reason {
                    dekto_core::AlertDismissReason::WindowClosed => "window_closed",
                    dekto_core::AlertDismissReason::NativeCancelled => "native_cancelled",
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
    error: dekto_core::AlertServiceError,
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
    use dekto_core::{AlertRequestId, AlertResult, NodeId};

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
                    0 => state.stop(
                        StopReason::Decode {
                            message: "test".into(),
                        },
                        encode::Fatal::Decode("test".into()),
                    ),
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
    module: super::Persistent<rquickjs::Atom<'static>>,
    function: super::Persistent<rquickjs::Atom<'static>>,
    arguments: super::Persistent<rquickjs::Atom<'static>>,
    /// A storage request's `keys` and `values`.
    storage_keys: super::Persistent<rquickjs::Atom<'static>>,
    storage_values: super::Persistent<rquickjs::Atom<'static>>,
    /// A dialog request's option names.
    dialog: dialog_request::Keys,
    /// A notification post's member names.
    notification: notification_request::Keys,
    /// The prototypes a module argument's arrays and objects must have.
    array_prototype: super::Persistent<super::Object<'static>>,
    object_prototype: super::Persistent<super::Object<'static>>,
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
            module: super::Persistent::save(ctx, rquickjs::Atom::from_str(ctx.clone(), "module")?),
            function: super::Persistent::save(
                ctx,
                rquickjs::Atom::from_str(ctx.clone(), "function")?,
            ),
            arguments: super::Persistent::save(
                ctx,
                rquickjs::Atom::from_str(ctx.clone(), "arguments")?,
            ),
            storage_keys: super::Persistent::save(
                ctx,
                rquickjs::Atom::from_str(ctx.clone(), "keys")?,
            ),
            storage_values: super::Persistent::save(
                ctx,
                rquickjs::Atom::from_str(ctx.clone(), "values")?,
            ),
            dialog: dialog_request::Keys::new(ctx)?,
            notification: notification_request::Keys::new(ctx)?,
            array_prototype: super::Persistent::save(
                ctx,
                ctx.eval::<super::Object, _>("Array.prototype")?,
            ),
            object_prototype: super::Persistent::save(
                ctx,
                ctx.eval::<super::Object, _>("Object.prototype")?,
            ),
        })
    }
}

fn service_error<'js>(
    ctx: &Ctx<'js>,
    error: dekto_core::HostApiError,
) -> rquickjs::Result<Value<'js>> {
    let message = error.to_string();
    let exception = Exception::from_message(ctx.clone(), &message)?;
    define_own(exception.as_object(), "message", message)?;
    define_own(exception.as_object(), "code", error.code())?;
    Ok(exception.into_value())
}

fn throw_service(ctx: &Ctx<'_>, error: dekto_core::HostApiError) -> rquickjs::Error {
    match service_error(ctx, error) {
        Ok(value) => ctx.throw(value),
        Err(error) => error,
    }
}

fn service_string(
    value: Value<'_>,
    cap: usize,
    keys: &ServiceKeys,
) -> Result<String, dekto_core::HostApiError> {
    use dekto_core::HostApiError;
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

/// Reads the member `key` of a request once, with `[[Get]]`, so a getter runs; a getter's
/// exception, or the engine's, is left pending for the caller.
///
/// # Errors
/// `invalid_argument` when the read throws.
fn read<'js>(
    object: &super::Object<'js>,
    key: &super::Persistent<rquickjs::Atom<'static>>,
) -> Result<Value<'js>, dekto_core::HostApiError> {
    key.clone()
        .restore(object.ctx())
        .and_then(|atom| object.get(atom))
        .map_err(|_| dekto_core::HostApiError::InvalidArgument)
}

/// Reads `key` only when the request has it, so an absent optional runs no getter.
///
/// # Errors
/// As [`read`].
fn read_if<'js>(
    object: &super::Object<'js>,
    key: &super::Persistent<rquickjs::Atom<'static>>,
    present: bool,
) -> Result<Option<Value<'js>>, dekto_core::HostApiError> {
    present.then(|| read(object, key)).transpose()
}

enum ServiceRequest {
    Clipboard(dekto_core::ClipboardRequest),
    Link(dekto_core::LinkRequest),
}

fn service_decode(
    value: Value<'_>,
    clipboard: bool,
    roots: &[dekto_core::NodeId],
    keys: &ServiceKeys,
) -> Result<ServiceRequest, dekto_core::HostApiError> {
    use dekto_core::{ClipboardOperation, HostApiError, LinkOperation};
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
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the finite integral native-root range is exactly representable"
    )]
    let root = dekto_core::NodeId::new(number as u64).map_err(|_| HostApiError::InvalidRoot)?;
    dekto_core::validate_host_root(root, roots)?;
    let op = service_string(object.get("op").map_err(|_| invalid())?, 16, keys)?;
    if clipboard {
        let operation = match op.as_str() {
            "get_string" if present == 3 => ClipboardOperation::GetString,
            "set_string" if present == 7 => ClipboardOperation::SetString {
                text: service_string(
                    object.get("text").map_err(|_| invalid())?,
                    dekto_core::MAX_CLIPBOARD_BYTES,
                    keys,
                )?,
            },
            _ => return Err(invalid()),
        };
        Ok(ServiceRequest::Clipboard(dekto_core::ClipboardRequest {
            root,
            operation,
        }))
    } else {
        if present != 7 {
            return Err(invalid());
        }
        let op = <LinkOperation as dekto_core::WireEnum>::from_wire(&op).ok_or_else(invalid)?;
        let url = service_string(
            object.get("url").map_err(|_| invalid())?,
            dekto_core::MAX_URL_BYTES,
            keys,
        )?;
        dekto_core::validate_url(&url)?;
        Ok(ServiceRequest::Link(dekto_core::LinkRequest {
            root,
            op,
            url,
        }))
    }
}

impl Session {
    /// The admission checks every host service makes, in order, before it reads a field of
    /// the request: acknowledged, not reentrant, not stopped, and not `busy`.
    fn admission(&self, busy: bool) -> Option<dekto_core::HostApiError> {
        use dekto_core::HostApiError;
        match &*self.phase.borrow() {
            Phase::Awaiting => Some(HostApiError::NotReady),
            Phase::Decoding | Phase::Acknowledging => Some(HostApiError::Reentrant),
            Phase::Stopped { .. } => Some(HostApiError::Stopped),
            Phase::Running if self.interrupt.load(Ordering::Acquire) => Some(HostApiError::Stopped),
            Phase::Running if busy => Some(HostApiError::Busy),
            Phase::Running => None,
        }
    }

    pub(super) fn service<'js>(
        &self,
        ctx: &Ctx<'js>,
        value: Value<'js>,
        clipboard: bool,
        roots: &[dekto_core::NodeId],
        sink: &dyn Fn(Output),
        keys: &ServiceKeys,
    ) -> rquickjs::Result<rquickjs::Promise<'js>> {
        use dekto_core::HostApiError;
        let resolvers = if clipboard {
            &self.clipboard_resolvers
        } else {
            &self.linking_resolvers
        };
        let error = self
            .admission(resolvers.pending())
            .or_else(|| (roots.len() != 1).then_some(HostApiError::InvalidRoot));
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
                        matches!(request.operation, dekto_core::ClipboardOperation::GetString),
                    )
                    .map_err(|_| throw_service(ctx, HostApiError::Submission))?;
                self.next_clipboard.set(id.next());
                Output::ClipboardRequest {
                    command: dekto_core::ClipboardCommand { id, request },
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
                    command: dekto_core::LinkCommand { id, request },
                    reply: super::transport::LinkReply {
                        slot: self.linking_slot.clone(),
                        id,
                    },
                }
            }
            Err(error) => return Err(throw_service(ctx, error)),
        };
        resolvers.insert(PromiseResolvers {
            resolve: super::Persistent::save(ctx, resolve),
            reject: super::Persistent::save(ctx, reject),
        });
        sink(output);
        Ok(promise)
    }

    pub(super) fn complete_clipboard(
        &self,
        ctx: &Ctx<'_>,
        result: Result<dekto_core::ClipboardResult, dekto_core::HostApiError>,
    ) -> rquickjs::Result<()> {
        self.complete_service(
            ctx,
            &self.clipboard_resolvers,
            result.map(|result| match result {
                dekto_core::ClipboardResult::String(text) => {
                    rquickjs::String::from_str(ctx.clone(), &text).map(rquickjs::String::into_value)
                }
                dekto_core::ClipboardResult::Written => Ok(Value::new_undefined(ctx.clone())),
            }),
        )
    }

    pub(super) fn complete_link(
        &self,
        ctx: &Ctx<'_>,
        result: Result<dekto_core::LinkResult, dekto_core::HostApiError>,
    ) -> rquickjs::Result<()> {
        self.complete_service(
            ctx,
            &self.linking_resolvers,
            result.map(|result| {
                Ok(match result {
                    dekto_core::LinkResult::Opened => Value::new_undefined(ctx.clone()),
                    dekto_core::LinkResult::CanOpen(value) => Value::new_bool(ctx.clone(), value),
                })
            }),
        )
    }

    fn complete_service<'js>(
        &self,
        ctx: &Ctx<'js>,
        slot: &PendingResolvers,
        result: Result<rquickjs::Result<Value<'js>>, dekto_core::HostApiError>,
    ) -> rquickjs::Result<()> {
        let resolvers = slot.consume();
        let (success, built) = match result {
            Ok(value) => (true, value),
            Err(error) => (false, service_error(ctx, error)),
        };
        self.settle(ctx, resolvers, success, built)
    }

    /// Fulfils (`success`) or rejects a released request's Promise with `built`. A
    /// catchable throw while building it (an inherited setter on `Error.prototype`)
    /// rejects with the thrown value instead, so the Promise never stays pending; only
    /// termination and memory exhaustion keep unwinding.
    fn settle<'js>(
        &self,
        ctx: &Ctx<'js>,
        resolvers: PromiseResolvers,
        success: bool,
        built: rquickjs::Result<Value<'js>>,
    ) -> rquickjs::Result<()> {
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

pub(crate) mod color_scheme;

pub(crate) mod dialog;

mod dialog_request;

#[cfg(test)]
mod dialog_tests;

pub(crate) mod file_calls;

#[cfg(test)]
mod file_tests;

pub(crate) mod http_calls;

mod module_calls;

mod module_values;
pub(crate) use module_values::event as module_event;

mod notification_request;

pub(crate) mod notifications;

#[cfg(test)]
mod notification_tests;

pub(crate) mod quit;

pub(crate) mod socket_calls;

pub(crate) mod storage;

#[cfg(test)]
mod service_tests;
