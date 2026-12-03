use super::{
    AtomicBool, Context, Ctx, Ordering, Output, Persistent, Rc, RefCell, Runtime, Session, Value,
};

/// Recognises the two values `QuickJS` throws when an allocation fails.
///
/// `JS_ThrowOutOfMemory` (quickjs.c) throws `InternalError: out of memory`; when even
/// that error cannot be allocated, `JS_ThrowError2` throws `null` instead. A bundle can
/// throw either value itself, so a deliberate `throw null` is also treated as heap
/// exhaustion; `docs/host.md` states that contract. Reading an ASCII message needs no
/// engine allocation (`JS_ToCStringLen2` returns the string's own bytes).
pub(super) fn out_of_memory<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> bool {
    if value.is_null() {
        return true;
    }
    if !value.is_error() {
        return false;
    }
    let read = |key: &str| {
        let text = value
            .as_object()
            .and_then(|object| object.get::<_, rquickjs::String<'_>>(key).ok())
            .and_then(|text| text.to_string().ok());
        // A hostile getter must not leave a pending exception behind.
        let _ = ctx.catch();
        text
    };
    read("message").as_deref() == Some("out of memory")
        && read("name").as_deref() == Some("InternalError")
}

pub(super) fn report<'js>(
    ctx: &Ctx<'js>,
    value: &Value<'js>,
    sink: &dyn Fn(Output),
    session: &Session,
    rejection: bool,
) {
    // After exhaustion every exception is the interrupt or a consequence of it.
    if session.exhausted()
        || (out_of_memory(ctx, value) && session.exhaust())
        || session.exhaust_if_interrupted_full(ctx, value)
    {
        let _ = ctx.catch();
        return;
    }
    let message = value
        .as_string()
        .and_then(|value| value.to_string().ok())
        .or_else(|| {
            value
                .as_object()
                .and_then(|object| object.get::<_, String>("message").ok())
        })
        .unwrap_or_else(|| format!("{value:?}"));
    let stack = value
        .as_object()
        .and_then(|object| object.get::<_, String>("stack").ok())
        .unwrap_or_default();
    let name = value
        .is_error()
        .then(|| value.as_object())
        .flatten()
        .and_then(|object| object.get::<_, String>("name").ok());
    let _ = ctx.catch();
    sink(Output::Exception {
        name,
        message,
        stack,
        rejection,
    });
}

pub(super) fn checked<T>(
    ctx: &Ctx<'_>,
    result: rquickjs::Result<T>,
    sink: &dyn Fn(Output),
    session: &Session,
) -> Option<T> {
    if result.is_err() {
        report(ctx, &ctx.catch(), sink, session, false);
    }
    result.ok()
}

struct Rejection {
    promise: Persistent<Value<'static>>,
    reason: Persistent<Value<'static>>,
}

pub(super) struct Rejections {
    pending: Rc<RefCell<Vec<Rejection>>>,
}

impl Rejections {
    pub(super) fn install(runtime: &Runtime) -> Self {
        let pending = Rc::new(RefCell::new(Vec::<Rejection>::new()));
        let tracker = pending.clone();
        runtime.set_host_promise_rejection_tracker(Some(Box::new(
            move |ctx, promise, reason, handled| {
                let promise = Persistent::save(&ctx, promise);
                if handled {
                    tracker
                        .borrow_mut()
                        .retain(|entry| entry.promise != promise);
                } else {
                    tracker.borrow_mut().push(Rejection {
                        promise,
                        reason: Persistent::save(&ctx, reason),
                    });
                }
            },
        )));
        Self { pending }
    }

    pub(super) fn report(&self, context: &Context, sink: &dyn Fn(Output), session: &Session) {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for rejection in pending {
            context.with(|ctx| {
                if let Some(reason) = checked(&ctx, rejection.reason.restore(&ctx), sink, session) {
                    report(&ctx, &reason, sink, session, true);
                }
            });
        }
    }
}

// The hook owns Persistent values. Clear it on every exit path before dropping the runtime.
pub(super) struct RejectionGuard<'runtime>(pub(super) &'runtime Runtime);

impl Drop for RejectionGuard<'_> {
    fn drop(&mut self) {
        self.0.set_host_promise_rejection_tracker(None);
    }
}

pub(super) fn drain(
    runtime: &Runtime,
    sink: &dyn Fn(Output),
    session: &Session,
    shutdown: &AtomicBool,
) {
    while !shutdown.load(Ordering::Acquire) {
        match runtime.execute_pending_job() {
            Ok(false) => break,
            Ok(true) => {}
            Err(error) => error.0.with(|ctx| {
                let value = ctx.catch();
                report(&ctx, &value, sink, session, false);
            }),
        }
    }
}
