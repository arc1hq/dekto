use super::{AtomicBool, Context, Ctx, Ordering, Output, Persistent, Rc, RefCell, Runtime, Value};

pub(super) fn report(ctx: &Ctx<'_>, value: &Value<'_>, sink: &dyn Fn(Output), rejection: bool) {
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
    let _ = ctx.catch();
    sink(Output::Exception {
        message,
        stack,
        rejection,
    });
}

pub(super) fn checked<T>(
    ctx: &Ctx<'_>,
    result: rquickjs::Result<T>,
    sink: &dyn Fn(Output),
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            let value = ctx.catch();
            if value.is_null() {
                sink(Output::Exception {
                    message: error.to_string(),
                    stack: String::new(),
                    rejection: false,
                });
            } else {
                report(ctx, &value, sink, false);
            }
            None
        }
    }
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

    pub(super) fn report(&self, context: &Context, sink: &dyn Fn(Output)) {
        let pending = std::mem::take(&mut *self.pending.borrow_mut());
        for rejection in pending {
            context.with(|ctx| {
                if let Some(reason) = checked(&ctx, rejection.reason.restore(&ctx), sink) {
                    report(&ctx, &reason, sink, true);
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

pub(super) fn drain(runtime: &Runtime, sink: &dyn Fn(Output), shutdown: &AtomicBool) {
    while !shutdown.load(Ordering::Acquire) {
        match runtime.execute_pending_job() {
            Ok(false) => break,
            Ok(true) => {}
            Err(error) => error.0.with(|ctx| {
                let value = ctx.catch();
                report(&ctx, &value, sink, false);
            }),
        }
    }
}
