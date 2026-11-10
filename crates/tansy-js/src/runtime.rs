use super::{
    ApplyError, Arc, AtomicBool, Clock, Context, Message, Options, Ordering, Output, Phase, Rc,
    Receiver, RefCell, RejectionGuard, Rejections, Runtime, Scheduler, Session, Source, StopReason,
    checked, decode, deliver, drain, encode, install,
};

pub(super) fn run(
    options: Options,
    receiver: &Receiver<Message>,
    shutdown: &Arc<AtomicBool>,
    sink: &Rc<dyn Fn(Output)>,
    clock: &Rc<dyn Clock>,
    fatal_receiver: &Receiver<ApplyError>,
) -> rquickjs::Result<StopReason> {
    let runtime = Runtime::new()?;
    runtime.set_memory_limit(options.limits.memory_bytes);
    runtime.set_max_stack_size(options.limits.stack_bytes);
    let interrupt = shutdown.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || interrupt.load(Ordering::Acquire))));
    let rejections = Rejections::install(&runtime);
    let _rejection_guard = RejectionGuard(&runtime);
    let context = Context::full(&runtime)?;
    let state = Rc::new(Session {
        phase: RefCell::new(Phase::Awaiting),
    });
    let scheduler = Rc::new(RefCell::new(Scheduler::default()));
    let keys = context.with(|ctx| decode::Keys::new(&ctx).map(Rc::new))?;
    let control = install(&context, options, &state, sink, clock, &scheduler, &keys)?;
    drain(&runtime, sink.as_ref(), shutdown);
    rejections.report(&context, sink.as_ref());
    sink(Output::Ready);
    let mut source = Source::Native;
    let mut pending = None;
    while !shutdown.load(Ordering::Acquire) {
        if let Ok(error) = fatal_receiver.try_recv() {
            state.stop(StopReason::Apply, encode::Fatal::Apply(error));
        }
        let fatal = state.take_fatal();
        if let Some(fatal) = fatal {
            context.with(|ctx| {
                checked(
                    &ctx,
                    deliver(&ctx, &control, "fatal", encode::fatal(&ctx, &fatal)),
                    sink.as_ref(),
                );
            });
            drain(&runtime, sink.as_ref(), shutdown);
            rejections.report(&context, sink.as_ref());
        }
        if state.stopped() {
            break;
        }
        let mut worked = false;
        if source == Source::Native {
            let message = pending.take().or_else(|| receiver.try_recv().ok());
            if let Some(message) = message {
                worked = true;
                match message {
                    Message::Event(event) => context.with(|ctx| {
                        let data = encode::event(&ctx, &event);
                        checked(&ctx, deliver(&ctx, &control, "event", data), sink.as_ref());
                    }),
                    #[cfg(test)]
                    Message::Apply(error) => {
                        state.stop(StopReason::Apply, encode::Fatal::Apply(error));
                    }
                    Message::Wake => {}
                }
            }
        } else {
            let callback = scheduler.borrow_mut().take(source, clock.now());
            if let Some(callback) = callback {
                worked = true;
                context.with(|ctx| {
                    let result = callback
                        .restore(&ctx)
                        .and_then(|callback| callback.call::<_, ()>(()));
                    checked(&ctx, result, sink.as_ref());
                });
            }
        }
        drain(&runtime, sink.as_ref(), shutdown);
        rejections.report(&context, sink.as_ref());
        source = source.next();
        if !worked && source == Source::Native && !state.stopped() {
            let timeout = scheduler.borrow().delay(clock.now());
            pending = clock.wait(receiver, timeout);
        }
    }
    drop(control);
    Ok(state.reason())
}
