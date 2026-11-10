use super::{
    Clock, ConsoleLevel, Context, Ctx, Exception, Function, Object, Options, Output, Persistent,
    Rc, RefCell, Scheduler, Session, Value, checked, decode, encode,
};

pub(super) fn install(
    context: &Context,
    options: Options,
    state: &Rc<Session>,
    sink: &Rc<dyn Fn(Output)>,
    clock: &Rc<dyn Clock>,
    scheduler: &Rc<RefCell<Scheduler>>,
    keys: &Rc<decode::Keys>,
) -> rquickjs::Result<Persistent<Object<'static>>> {
    context.with(|ctx| -> rquickjs::Result<_> {
        let expected = options.startup.version;
        let ack_keys = Rc::downgrade(keys);
        let commit_keys = Rc::downgrade(keys);
        let ack_state = state.clone();
        let ack_sink = sink.clone();
        let acknowledge = Function::new(ctx.clone(), move |ctx: Ctx<'_>, value: Value<'_>| {
            let ack_keys = ack_keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            ack_state.acknowledge(&ctx, value, expected, ack_sink.as_ref(), &ack_keys)
        })?;
        let commit_state = state.clone();
        let commit_sink = sink.clone();
        let commit = Function::new(ctx.clone(), move |ctx: Ctx<'_>, value: Value<'_>| {
            let keys = commit_keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            commit_state.commit(&ctx, value, commit_sink.as_ref(), &keys)
        })?;
        let console_sink = sink.clone();
        let output = Function::new(ctx.clone(), move |level: String, text: String| {
            let level = match level.as_str() {
                "info" => ConsoleLevel::Info,
                "warn" => ConsoleLevel::Warn,
                "error" => ConsoleLevel::Error,
                "debug" => ConsoleLevel::Debug,
                _ => ConsoleLevel::Log,
            };
            console_sink(Output::Console { level, text });
        })?;
        // Function callbacks are 'static; an owned monotonic origin provides performance.now.
        let task_clock = clock.clone();
        let now = Function::new(ctx.clone(), move || task_clock.now())?;
        let microtask = Function::new(ctx.clone(), |ctx: Ctx<'_>, value: Value<'_>| {
            let function = value
                .as_function()
                .ok_or_else(|| Exception::throw_type(&ctx, "callback must be a function"))?;
            function.defer(())
        })?;
        let schedule_tasks = Rc::downgrade(scheduler);
        let schedule_clock = clock.clone();
        let schedule = Function::new(
            ctx.clone(),
            move |kind: u8, callback: Function<'_>, delay: f64| {
                let ctx = callback.ctx().clone();
                let callback = Persistent::save(&ctx, callback);
                let schedule_tasks = schedule_tasks.upgrade().ok_or(rquickjs::Error::Unknown)?;
                schedule_tasks.borrow_mut().schedule(
                    &ctx,
                    callback,
                    kind,
                    delay,
                    schedule_clock.now(),
                )
            },
        )?;
        let clear_tasks = Rc::downgrade(scheduler);
        let clear = Function::new(ctx.clone(), move |id: f64| {
            if id.is_finite() && id.fract() == 0.0 && (1.0..=9_007_199_254_740_991.0).contains(&id)
            {
                // The finite positive safe-integer check makes this exact.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                if let Some(clear_tasks) = clear_tasks.upgrade() {
                    clear_tasks.borrow_mut().clear(id as u64);
                }
            }
        })?;
        let bootstrap: Function = ctx.eval(include_str!("host.js"))?;
        let startup = encode::startup(&ctx, &options.startup)?;
        let timers = Object::new(ctx.clone())?;
        timers.set("schedule", schedule)?;
        timers.set("clear", clear)?;
        let control: Object =
            bootstrap.call((startup, acknowledge, commit, output, now, microtask, timers))?;
        let mut eval = rquickjs::context::EvalOptions::default();
        eval.filename = Some(options.name);
        eval.strict = false;
        checked(
            &ctx,
            ctx.eval_with_options::<Value, _>(options.source, eval),
            sink.as_ref(),
        );
        Ok(Persistent::save(&ctx, control))
    })
}

pub(super) fn deliver<'js>(
    ctx: &Ctx<'js>,
    control: &Persistent<Object<'static>>,
    kind: &str,
    data: rquickjs::Result<Value<'js>>,
) -> rquickjs::Result<()> {
    let control = control.clone().restore(ctx)?;
    let function: Function = control.get("native")?;
    function.call((kind, data?))
}
