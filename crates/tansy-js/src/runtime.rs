use super::{
    ApplyError, Arc, AtomicBool, Clock, Context, Message, Options, Ordering, Output, Rc, Receiver,
    RefCell, RejectionGuard, Rejections, Reserve, ReserveGuard, Runtime, Scheduler, Session,
    Source, StopReason, Watchdog, checked, decode, deliver, drain, encode, heap_probe, install,
};

#[derive(Debug, thiserror::Error)]
pub(super) enum RunError {
    #[error(transparent)]
    Engine(#[from] rquickjs::Error),
    #[error(transparent)]
    Transport(#[from] super::Error),
}

pub(super) fn run(
    options: Options,
    receiver: &Receiver<Message>,
    shutdown: &Arc<AtomicBool>,
    sink: &Rc<dyn Fn(Output)>,
    clock: &Rc<dyn Clock>,
    fatal_receiver: &Receiver<ApplyError>,
    inbox: &super::transport::Inbox,
) -> Result<StopReason, RunError> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(options.limits.memory_bytes);
    runtime.set_max_stack_size(options.limits.stack_bytes);
    let rejections = Rejections::install(&runtime);
    let _rejection_guard = RejectionGuard(&runtime);
    let context = Context::full(&runtime)?;
    let reserve = Rc::new(Reserve::arm(&context, options.limits.memory_bytes)?);
    let _reserve_guard = ReserveGuard(&reserve);
    let watchdog = interrupt_on_stop(&context, shutdown, &reserve);
    // Heap exhaustion raises the shutdown flag, so the interrupt handler above stops JS.
    let state = Rc::new(Session::new(
        options.limits.memory_bytes,
        shutdown.clone(),
        reserve.clone(),
    ));
    let scheduler = Rc::new(RefCell::new(Scheduler::default()));
    let keys = context.with(|ctx| decode::Keys::new(&ctx).map(Rc::new))?;
    let control = install(&context, options, &state, sink, clock, &scheduler, &keys)?;
    watchdog.reset();
    drain(&runtime, sink.as_ref(), &state, shutdown);
    rejections.report(&context, sink.as_ref(), &state);
    sink(Output::Ready);
    let mut source = Source::Native;
    let mut pending = None;
    while !shutdown.load(Ordering::Acquire) {
        if let Ok(error) = fatal_receiver.try_recv() {
            state.stop(StopReason::Apply, encode::Fatal::Apply(error));
        }
        let fatal = state.take_fatal();
        if let Some(fatal) = fatal {
            watchdog.reset();
            context.with(|ctx| {
                checked(
                    &ctx,
                    deliver(&ctx, &control, "fatal", encode::fatal(&ctx, &fatal)),
                    sink.as_ref(),
                    &state,
                );
            });
            watchdog.reset();
            drain(&runtime, sink.as_ref(), &state, shutdown);
            rejections.report(&context, sink.as_ref(), &state);
        }
        if state.stopped() {
            break;
        }
        let mut worked = false;
        if source == Source::Native {
            while let Some(message) = pending.take().or_else(|| receiver.try_recv().ok()) {
                match message {
                    #[cfg(test)]
                    Message::Apply(error) => {
                        state.stop(StopReason::Apply, encode::Fatal::Apply(error));
                    }
                    Message::Wake => {}
                }
            }
            if !state.stopped()
                && let Some(event) = inbox.pop()?
            {
                worked = true;
                watchdog.reset();
                context.with(|ctx| {
                    let data = encode::event(&ctx, &event);
                    checked(
                        &ctx,
                        deliver(&ctx, &control, "event", data),
                        sink.as_ref(),
                        &state,
                    );
                });
            }
        } else {
            let callback = scheduler.borrow_mut().take(source, clock.now());
            if let Some(callback) = callback {
                worked = true;
                watchdog.reset();
                context.with(|ctx| {
                    let result = callback
                        .restore(&ctx)
                        .and_then(|callback| callback.call::<_, ()>(()));
                    checked(&ctx, result, sink.as_ref(), &state);
                });
            }
        }
        watchdog.reset();
        drain(&runtime, sink.as_ref(), &state, shutdown);
        rejections.report(&context, sink.as_ref(), &state);
        source = source.next();
        if !worked && source == Source::Native && !state.stopped() {
            let timeout = scheduler.borrow().delay(clock.now());
            // Recheck after the other sources: a post may have raced with the native turn.
            // The empty check and idle flag share the same lock as every post.
            if inbox.park()? {
                pending = clock.wait(receiver, timeout);
            }
        }
    }
    drop(control);
    Ok(state.reason())
}

/// Installs the interrupt handler, which stops running JS once `shutdown` is raised
/// and raises it itself when the watchdog finds a bundle spinning on a full heap.
/// Returns the watchdog, which the event loop resets before every entry.
fn interrupt_on_stop(
    context: &Context,
    shutdown: &Arc<AtomicBool>,
    reserve: &Rc<Reserve>,
) -> Rc<Watchdog> {
    let interrupt = shutdown.clone();
    let interrupt_reserve = reserve.clone();
    let watchdog = Rc::new(Watchdog::new(reserve.bytes()));
    let interrupt_watchdog = watchdog.clone();
    // A bundle that swallows every allocation failure on a full heap never reaches
    // native again; the watchdog stops it as exhausted, which the stop's
    // classification reports as `OutOfMemory`. Once raised the flag stays raised, so
    // every later interrupt check unwinds again. Releasing the reserve first gives the
    // engine room for its uncatchable error.
    heap_probe::set_interrupt_handler(context, move |probe| {
        if !interrupt.load(Ordering::Acquire)
            && interrupt_watchdog.check(|bytes| probe.has_headroom(bytes))
        {
            interrupt_reserve.mark_exhausted();
            interrupt.store(true, Ordering::Release);
        }
        let stop = interrupt.load(Ordering::Acquire);
        if stop {
            interrupt_reserve.release();
        }
        stop
    });
    watchdog
}
