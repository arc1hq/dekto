use crate::properties::define_own;
use crate::transport::MAX_ENVIRONMENT_ROOTS;

use super::{
    Clock, ConsoleLevel, Context, Ctx, Exception, Function, Object, Options, Output, Persistent,
    Rc, RefCell, Scheduler, Session, Value, checked, decode, diagnostics::out_of_memory, encode,
};

/// What native logs when `caught` stops the session for `null`, the value `QuickJS`
/// throws when it cannot even allocate its out-of-memory error.
const CAUGHT_NULL: &str = "Dekto React error: out of memory (JS heap exhausted; engine threw null)";

pub(super) struct Control {
    object: Persistent<Object<'static>>,
    // Native closures hold weak keys, preventing a QuickJS function/context reference cycle.
    _service_keys: Rc<crate::session::ServiceKeys>,
    // The web helpers' intrinsics, held the same way and dropped with the session.
    _web_keys: Rc<crate::web::Keys>,
    // What fetch's request primitive was built with, held the same way.
    _http_keys: Rc<crate::session::http_calls::HttpKeys>,
    // What `files` decodes requests with, held the same way.
    _file_keys: Rc<crate::session::file_calls::FileKeys>,
}

/// What the host is installed from, before the bundle runs.
pub(super) struct Installing<'run> {
    pub(super) options: Options,
    /// The update status JS starts with, read before the bundle runs, and where
    /// `applyUpdate` sends the session's request to try the pending package now.
    pub(super) updates: &'run crate::UpdateFeed,
    pub(super) state: &'run Rc<Session>,
    pub(super) sink: &'run Rc<dyn Fn(Output)>,
    pub(super) clock: &'run Rc<dyn Clock>,
    pub(super) scheduler: &'run Rc<RefCell<Scheduler>>,
    pub(super) keys: &'run Rc<decode::Keys>,
}

pub(super) fn install(context: &Context, installing: Installing<'_>) -> rquickjs::Result<Control> {
    let Installing {
        options,
        updates,
        state,
        sink,
        clock,
        scheduler,
        keys,
    } = installing;
    context.with(|ctx| -> rquickjs::Result<_> {
        let expected = options.startup.version;
        let ack_keys = Rc::downgrade(keys);
        let ack_state = state.clone();
        let ack_sink = sink.clone();
        let acknowledge = Function::new(ctx.clone(), move |ctx: Ctx<'_>, value: Value<'_>| {
            let ack_keys = ack_keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
            ack_state.acknowledge(&ctx, value, expected, ack_sink.as_ref(), &ack_keys)
        })?;
        let commit = commit_function(
            &ctx,
            state.clone(),
            sink.clone(),
            Rc::downgrade(keys),
            options.startup.fonts.clone(),
        )?;
        let caught = caught_function(&ctx, state.clone(), sink.clone())?;
        let alert = alert_function(
            &ctx,
            state.clone(),
            sink.clone(),
            Rc::downgrade(keys),
            options.startup.roots.clone(),
        )?;
        let services = services(&ctx, state, sink, &options.startup.roots, &options.files)?;
        let module = module_function(
            &ctx,
            state.clone(),
            Rc::downgrade(&services.keys),
            options.modules.clone(),
        )?;
        let modules = listed_modules(&ctx, &options.modules)?;
        let set_color_scheme = crate::session::color_scheme::function(
            &ctx,
            state.clone(),
            sink.clone(),
            Rc::downgrade(&services.keys),
        )?;
        let storage = crate::session::storage::function(
            &ctx,
            state.clone(),
            Rc::downgrade(&services.keys),
            options.storage.clone(),
        )?;
        let output = console_output(&ctx, sink.clone(), state.clone())?;
        // Function callbacks are 'static; an owned monotonic origin provides performance.now.
        let task_clock = clock.clone();
        let now = Function::new(ctx.clone(), move || task_clock.now())?;
        let microtask = microtask_function(&ctx)?;
        let timers = timers(&ctx, scheduler, clock)?;
        // Only asks: native decides on a thread of its own, so JS never waits for it.
        let feed = updates.clone();
        let apply_update = Function::new(ctx.clone(), move || feed.request_apply())?;
        let bootstrap: Function = ctx.eval(include_str!("host.js"))?;
        let startup = encode::startup(&ctx, &options.startup)?;
        let updates = self::updates(&ctx, &updates.initial())?;
        let session = Object::new(ctx.clone())?;
        define_own(&session, "acknowledge", acknowledge)?;
        define_own(&session, "commit", commit)?;
        define_own(&session, "caught", caught)?;
        define_own(&session, "alert", alert)?;
        services.define(&session)?;
        define_own(&session, "applyUpdate", apply_update)?;
        define_own(&session, "module", module)?;
        define_own(&session, "modules", modules)?;
        define_own(&session, "setColorScheme", set_color_scheme)?;
        define_own(&session, "storage", storage)?;
        define_own(
            &session,
            "quitListening",
            crate::session::quit::listening(&ctx, state.clone(), sink.clone())?,
        )?;
        define_own(&session, "environmentRoots", MAX_ENVIRONMENT_ROOTS)?;
        let control: Object =
            bootstrap.call((startup, session, output, now, microtask, timers, updates))?;
        let web = web_globals(
            &ctx,
            state,
            &options.http,
            &options.sockets,
            random_source(&options),
        )?;
        evaluate_bundle(&ctx, options.source, options.name, sink.as_ref(), state);
        Ok(Control {
            object: Persistent::save(&ctx, control),
            _service_keys: services.keys,
            _web_keys: web.keys,
            _http_keys: web.http_keys,
            _file_keys: services.file_keys,
        })
    })
}

/// Runs the app's bundle, as a classic script named `name` in every error.
fn evaluate_bundle(
    ctx: &Ctx<'_>,
    source: String,
    name: String,
    sink: &dyn Fn(Output),
    state: &Rc<Session>,
) {
    let mut eval = rquickjs::context::EvalOptions::default();
    eval.filename = Some(name);
    eval.strict = false;
    let result = ctx.eval_with_options::<Value, _>(source, eval);
    checked(ctx, result, sink, state);
}

/// `(callback) => void`: runs `callback` as a microtask, as `queueMicrotask` does.
fn microtask_function<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), |ctx: Ctx<'_>, value: Value<'_>| {
        let function = value
            .as_function()
            .ok_or_else(|| Exception::throw_type(&ctx, "callback must be a function"))?;
        function.defer(())
    })
}

/// Where `crypto` gets its bytes: the operating system. Outside tests there is no way to
/// name another source.
#[cfg(not(test))]
fn random_source(_options: &Options) -> crate::web::random::Source {
    crate::web::random::system
}

#[cfg(test)]
fn random_source(options: &Options) -> crate::web::random::Source {
    options.random
}

/// What the web globals' native functions hold weakly, kept for the session.
pub(crate) struct WebKeys {
    keys: Rc<crate::web::Keys>,
    http_keys: Rc<crate::session::http_calls::HttpKeys>,
}

/// Evaluates `web.js` with the native web helpers, fetch's request primitive and `body.js`,
/// after `host.js` (its timers and `performance.now`) and before the bundle. The helpers,
/// `send`, `cancel` and the socket functions stay in the prelude's closure: they are never on
/// `globalThis` or `__dekto`. The globals that load on first use follow it; `random` is where
/// `crypto` gets its bytes.
pub(crate) fn web_globals(
    ctx: &Ctx<'_>,
    state: &Rc<Session>,
    http: &crate::NativeHttp,
    sockets: &crate::NativeSockets,
    random: crate::web::random::Source,
) -> rquickjs::Result<WebKeys> {
    let helpers = crate::web::install(ctx)?;
    let request = crate::session::http_calls::functions(ctx, state, http)?;
    #[cfg(test)]
    expose_http(ctx, http, &request)?;
    let bodies = crate::web::load::evaluate(ctx, "dekto:body", include_str!("web/body.js"))?;
    let prelude = crate::web::load::evaluate(ctx, "dekto:web", include_str!("web.js"))?;
    let web = prelude.call((helpers.object, request.send, request.cancel, bodies))?;
    let functions = socket_functions(ctx, state, sockets, &request.keys)?;
    #[cfg(test)]
    expose_sockets(ctx, sockets, &functions)?;
    crate::web::load::install(ctx, web, random, functions)?;
    Ok(WebKeys {
        keys: helpers.keys,
        http_keys: request.keys,
    })
}

/// Test builds only, when `http` asks for it: the request primitive the prelude receives
/// is also the global `__dektoHttpTest`, `{send, cancel}`, for the tests of what native
/// refuses that the prelude never sends. In production it is reachable only through the
/// prelude.
#[cfg(test)]
fn expose_http<'js>(
    ctx: &Ctx<'js>,
    http: &crate::NativeHttp,
    request: &crate::session::http_calls::HttpFunctions<'js>,
) -> rquickjs::Result<()> {
    if !http.exposed {
        return Ok(());
    }
    let primitive = Object::new(ctx.clone())?;
    define_own(&primitive, "send", request.send.clone())?;
    define_own(&primitive, "cancel", request.cancel.clone())?;
    ctx.globals().prop(
        "__dektoHttpTest",
        rquickjs::object::Property::from(primitive).configurable(),
    )
}

/// The native functions `socket.js` is given: `{open, send, close, buffered}`.
fn socket_functions<'js>(
    ctx: &Ctx<'js>,
    state: &Rc<Session>,
    sockets: &crate::NativeSockets,
    keys: &Rc<crate::session::http_calls::HttpKeys>,
) -> rquickjs::Result<Object<'js>> {
    let functions = crate::session::socket_calls::functions(ctx, state, sockets, keys)?;
    let object = Object::new(ctx.clone())?;
    define_own(&object, "open", functions.open)?;
    define_own(&object, "send", functions.send)?;
    define_own(&object, "close", functions.close)?;
    define_own(&object, "buffered", functions.buffered)?;
    Ok(object)
}

/// Test builds only, when `sockets` asks for it: the socket functions are the global
/// `__dektoSocketTest`, for the tests of what native refuses that the prelude never sends.
#[cfg(test)]
fn expose_sockets<'js>(
    ctx: &Ctx<'js>,
    sockets: &crate::NativeSockets,
    functions: &Object<'js>,
) -> rquickjs::Result<()> {
    if !sockets.exposed {
        return Ok(());
    }
    ctx.globals().prop(
        "__dektoSocketTest",
        rquickjs::object::Property::from(functions.clone()).configurable(),
    )
}

/// The `schedule` and `clear` functions `host.js` builds the timer globals from.
fn timers<'js>(
    ctx: &Ctx<'js>,
    scheduler: &Rc<RefCell<Scheduler>>,
    clock: &Rc<dyn Clock>,
) -> rquickjs::Result<Object<'js>> {
    let schedule_tasks = Rc::downgrade(scheduler);
    let schedule_clock = clock.clone();
    let schedule = Function::new(
        ctx.clone(),
        move |kind: u8, callback: Function<'_>, delay: f64| {
            let ctx = callback.ctx().clone();
            let callback = Persistent::save(&ctx, callback);
            let schedule_tasks = schedule_tasks.upgrade().ok_or(rquickjs::Error::Unknown)?;
            schedule_tasks
                .borrow_mut()
                .schedule(&ctx, callback, kind, delay, schedule_clock.now())
        },
    )?;
    let clear_tasks = Rc::downgrade(scheduler);
    let clear = Function::new(ctx.clone(), move |id: f64| {
        if id.is_finite() && id.fract() == 0.0 && (1.0..=9_007_199_254_740_991.0).contains(&id) {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the finite positive safe-integer check makes this exact"
            )]
            if let Some(clear_tasks) = clear_tasks.upgrade() {
                clear_tasks.borrow_mut().clear(id as u64);
            }
        }
    })?;
    let timers = Object::new(ctx.clone())?;
    define_own(&timers, "schedule", schedule)?;
    define_own(&timers, "clear", clear)?;
    Ok(timers)
}

pub(super) fn deliver<'js>(
    ctx: &Ctx<'js>,
    control: &Control,
    kind: &str,
    data: rquickjs::Result<Value<'js>>,
) -> rquickjs::Result<()> {
    let control = control.object.clone().restore(ctx)?;
    let function: Function = control.get("native")?;
    function.call((kind, data?))
}

/// Builds `caught`. React catches render failures, including the engine's
/// out-of-memory values, and keeps its old tree; the renderer hands each caught value
/// to native here. Heap exhaustion is logged here, before JS runs again: the stop
/// raises the interrupt, so whether a line the renderer wrote after `caught` reached
/// native would depend on where the engine's next interrupt poll falls. Classifying
/// and logging read a few properties and allocate nothing on the engine heap.
fn caught_function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |value: Value<'_>| {
        let ctx = value.ctx();
        if out_of_memory(ctx, &value) && state.exhaust() {
            let text = if value.is_null() {
                CAUGHT_NULL.to_owned()
            } else {
                format!("Dekto React error {}", inspect_error(ctx, &value, None))
            };
            sink(Output::Console {
                level: ConsoleLevel::Error,
                text,
            });
        }
    })
}

// Reading existing Error strings in native code does not need JS heap for formatting.
fn inspect_error<'js>(
    ctx: &Ctx<'js>,
    value: &Value<'js>,
    sanitize: Option<&Function<'js>>,
) -> String {
    let read = |key: &str| {
        let result = value
            .as_object()
            .and_then(|object| object.get::<_, rquickjs::String<'_>>(key).ok())
            .and_then(|text| console_string(text, sanitize).ok());
        // A hostile getter must not leave a pending exception on the console path.
        let _ = ctx.catch();
        result
    };
    let name = read("name").unwrap_or_else(|| "Error".into());
    let message = read("message").unwrap_or_default();
    let stack = read("stack").unwrap_or_default();
    let heading = if message.is_empty() {
        name
    } else {
        format!("{name}: {message}")
    };
    if stack.is_empty() || stack.starts_with(&heading) {
        if stack.is_empty() { heading } else { stack }
    } else {
        format!("{heading}\n{stack}")
    }
}

// Keep Error details even when JS inspection itself runs out of memory or is poisoned.
fn inspect_fallback<'js>(
    ctx: &Ctx<'js>,
    arguments: &rquickjs::Array<'js>,
    sanitize: Option<&Function<'js>>,
) -> String {
    let mut parts = Vec::new();
    for index in 0..arguments.len().min(32) {
        let value = arguments.get::<Value<'_>>(index);
        let _ = ctx.catch();
        let part = match value {
            Ok(value) if value.is_null() => "null".into(),
            Ok(value) if value.is_error() => inspect_error(ctx, &value, sanitize),
            Ok(value) => value
                .as_string()
                .and_then(|text| console_string(text.clone(), sanitize).ok())
                .unwrap_or_else(|| "[Uninspectable]".into()),
            Err(_) => "[Uninspectable]".into(),
        };
        let _ = ctx.catch();
        parts.push(part);
    }
    parts.join(" ")
}

// QuickJS encodes lone surrogates as invalid UTF-8; sanitize only that rare case in JS.
fn console_string<'js>(
    text: rquickjs::String<'js>,
    sanitize: Option<&Function<'js>>,
) -> rquickjs::Result<String> {
    match text.to_string() {
        Err(rquickjs::Error::Utf8(_)) => sanitize.ok_or(rquickjs::Error::Unknown)?.call((text,)),
        result => result,
    }
}

fn console_output<'js>(
    ctx: &Ctx<'js>,
    console_sink: Rc<dyn Fn(Output)>,
    session: Rc<Session>,
) -> rquickjs::Result<Function<'js>> {
    Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>,
              level: String,
              value: Value<'js>,
              original: rquickjs::function::Opt<rquickjs::Array<'js>>,
              sanitize: rquickjs::function::Opt<Function<'js>>| {
            // After heap exhaustion the interrupt ends JS at an arbitrary poll, so a
            // later line would arrive or not by that phase; none is forwarded. `caught`
            // logs the exhaustion itself.
            if session.exhausted() {
                return Ok(());
            }
            let mut text = if value.is_error() {
                inspect_error(&ctx, &value, sanitize.0.as_ref())
            } else {
                value
                    .as_string()
                    .ok_or(rquickjs::Error::Unknown)?
                    .to_string()?
            };
            let level = match level.as_str() {
                "info" => ConsoleLevel::Info,
                "warn" => ConsoleLevel::Warn,
                "error" => ConsoleLevel::Error,
                "debug" => ConsoleLevel::Debug,
                _ => ConsoleLevel::Log,
            };
            if let Some(arguments) = original.0 {
                text = inspect_fallback(&ctx, &arguments, sanitize.0.as_ref());
            }
            console_sink(Output::Console { level, text });
            Ok::<(), rquickjs::Error>(())
        },
    )
}

/// `__dekto.commit`: decodes each batch against the session's declared font `families`.
fn commit_function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
    keys: std::rc::Weak<decode::Keys>,
    families: dekto_core::FontFamilies,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |ctx: Ctx<'js>, value: Value<'js>| {
        let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
        state.commit(&ctx, value, sink.as_ref(), &keys, &families)
    })
}

fn alert_function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
    keys: std::rc::Weak<decode::Keys>,
    roots: Vec<dekto_core::NodeId>,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |ctx: Ctx<'js>, value: Value<'js>| {
        let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
        state.alert(&ctx, value, &roots, sink.as_ref(), &keys)
    })
}

// Every field is own data: bundle-installed prototype setters cannot intercept delivery.
pub(super) fn environment<'js>(
    ctx: &Ctx<'js>,
    snapshot: &dekto_core::EnvironmentSnapshot,
) -> rquickjs::Result<Value<'js>> {
    let object = Object::new(ctx.clone())?;
    define_own(&object, "root", snapshot.root.get())?;
    define_own(&object, "revision", snapshot.revision)?;
    match snapshot.color_scheme.map(dekto_core::WireEnum::as_wire) {
        Some(color) => define_own(&object, "color_scheme", color)?,
        None => define_own(&object, "color_scheme", Value::new_null(ctx.clone()))?,
    }
    let window = Object::new(ctx.clone())?;
    define_own(&window, "width", snapshot.window.width)?;
    define_own(&window, "height", snapshot.window.height)?;
    define_own(&window, "scale", snapshot.window.scale)?;
    define_own(&window, "font_scale", snapshot.window.font_scale)?;
    define_own(&object, "window", window)?;
    let titlebar = Object::new(ctx.clone())?;
    define_own(
        &titlebar,
        "style",
        dekto_core::WireEnum::as_wire(snapshot.titlebar.style),
    )?;
    define_own(&titlebar, "height", snapshot.titlebar.height)?;
    define_own(&titlebar, "leading", snapshot.titlebar.leading)?;
    define_own(&object, "titlebar", titlebar)?;
    define_own(&object, "locale", locale(ctx, &snapshot.locale)?)?;
    Ok(object.into_value())
}

/// The host interface 4 update status, `{ running: { kind, sequence, trial }, pending,
/// check }`, as own data; `host.js` freezes it and `running`. Every sequence is at most
/// [`crate::MAX_STATUS_SEQUENCE`], so each number is exact.
pub(super) fn updates<'js>(
    ctx: &Ctx<'js>,
    status: &crate::UpdateStatus,
) -> rquickjs::Result<Value<'js>> {
    let running = status.running();
    let package = Object::new(ctx.clone())?;
    define_own(
        &package,
        "kind",
        match running.kind {
            crate::PackageKind::Embedded => "embedded",
            crate::PackageKind::Stored => "stored",
        },
    )?;
    define_own(&package, "sequence", running.sequence)?;
    define_own(&package, "trial", running.trial)?;
    let object = Object::new(ctx.clone())?;
    define_own(&object, "running", package)?;
    match status.pending() {
        Some(sequence) => define_own(&object, "pending", sequence)?,
        None => define_own(&object, "pending", Value::new_null(ctx.clone()))?,
    }
    define_own(
        &object,
        "check",
        match status.check() {
            crate::UpdateCheck::None => "none",
            crate::UpdateCheck::Checking => "checking",
            crate::UpdateCheck::Installed => "installed",
            crate::UpdateCheck::NothingNewer => "nothing_newer",
            crate::UpdateCheck::Failed => "failed",
        },
    )?;
    Ok(object.into_value())
}

/// The v45 `locale` object (v49 arrays included), in wire key order; `host.js` freezes
/// it and its arrays.
fn locale<'js>(ctx: &Ctx<'js>, locale: &dekto_core::Locale) -> rquickjs::Result<Object<'js>> {
    fn strings<'js>(ctx: &Ctx<'js>, values: &[Box<str>]) -> rquickjs::Result<rquickjs::Array<'js>> {
        let array = rquickjs::Array::new(ctx.clone())?;
        // Name arrays hold at most 12 entries, so a u8 index is an integer atom that
        // needs no string allocation.
        for (index, value) in (0_u8..).zip(values) {
            define_own(array.as_object(), index, &**value)?;
        }
        Ok(array)
    }
    let object = Object::new(ctx.clone())?;
    define_own(&object, "tag", &*locale.tag)?;
    define_own(&object, "date_pattern", &*locale.date_pattern)?;
    define_own(&object, "long_date_pattern", &*locale.long_date_pattern)?;
    define_own(&object, "first_weekday", locale.first_weekday)?;
    define_own(&object, "digits", strings(ctx, &locale.digits)?)?;
    define_own(&object, "months", strings(ctx, &locale.months)?)?;
    define_own(
        &object,
        "months_standalone",
        strings(ctx, &locale.months_standalone)?,
    )?;
    define_own(
        &object,
        "months_standalone_abbreviated",
        strings(ctx, &locale.months_standalone_abbreviated)?,
    )?;
    define_own(&object, "weekdays", strings(ctx, &locale.weekdays)?)?;
    define_own(
        &object,
        "weekdays_very_short",
        strings(ctx, &locale.weekdays_very_short)?,
    )?;
    define_own(
        &object,
        "weekdays_standalone_short",
        strings(ctx, &locale.weekdays_standalone_short)?,
    )?;
    Ok(object)
}

fn service_function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    sink: Rc<dyn Fn(Output)>,
    keys: std::rc::Weak<crate::session::ServiceKeys>,
    roots: Vec<dekto_core::NodeId>,
    clipboard: bool,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |ctx: Ctx<'js>, value: Value<'js>| {
        let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
        state.service(&ctx, value, clipboard, &roots, sink.as_ref(), &keys)
    })
}

fn module_function<'js>(
    ctx: &Ctx<'js>,
    state: Rc<Session>,
    keys: std::rc::Weak<crate::session::ServiceKeys>,
    modules: crate::NativeModules,
) -> rquickjs::Result<Function<'js>> {
    Function::new(ctx.clone(), move |ctx: Ctx<'js>, value: Value<'js>| {
        let keys = keys.upgrade().ok_or(rquickjs::Error::Unknown)?;
        state.module(&ctx, value, &modules, &keys)
    })
}

/// The host interface 5 `modules` list, `[{ name, version, functions }]` in registration
/// order, as own data; `host.js` freezes it, each entry and each `functions` array.
fn listed_modules<'js>(
    ctx: &Ctx<'js>,
    modules: &crate::NativeModules,
) -> rquickjs::Result<rquickjs::Array<'js>> {
    let list = rquickjs::Array::new(ctx.clone())?;
    // At most `MAX_MODULES` entries, so a u32 index is exact.
    for (index, module) in (0_u32..).zip(modules.listed()) {
        let entry = Object::new(ctx.clone())?;
        define_own(&entry, "name", module.name)?;
        define_own(&entry, "version", module.version)?;
        let functions = rquickjs::Array::new(ctx.clone())?;
        for (position, function) in (0_u32..).zip(module.functions) {
            define_own(functions.as_object(), position, *function)?;
        }
        define_own(&entry, "functions", functions)?;
        define_own(list.as_object(), index, entry)?;
    }
    Ok(list)
}

struct ServiceFunctions<'js> {
    clipboard: Function<'js>,
    linking: Function<'js>,
    dialog: Function<'js>,
    notifications: Function<'js>,
    files: Function<'js>,
    keys: Rc<crate::session::ServiceKeys>,
    file_keys: Rc<crate::session::file_calls::FileKeys>,
}

impl<'js> ServiceFunctions<'js> {
    /// Defines `clipboard`, `linking`, `dialog`, `notifications` and `files` on the session
    /// object.
    fn define(&self, session: &Object<'js>) -> rquickjs::Result<()> {
        define_own(session, "clipboard", self.clipboard.clone())?;
        define_own(session, "linking", self.linking.clone())?;
        define_own(session, "dialog", self.dialog.clone())?;
        define_own(session, "notifications", self.notifications.clone())?;
        define_own(session, "files", self.files.clone())
    }
}

fn services<'js>(
    ctx: &Ctx<'js>,
    state: &Rc<Session>,
    sink: &Rc<dyn Fn(Output)>,
    roots: &[dekto_core::NodeId],
    files: &crate::NativeFiles,
) -> rquickjs::Result<ServiceFunctions<'js>> {
    let keys = Rc::new(crate::session::ServiceKeys::new(ctx)?);
    let clipboard = service_function(
        ctx,
        state.clone(),
        sink.clone(),
        Rc::downgrade(&keys),
        roots.to_vec(),
        true,
    )?;
    let linking = service_function(
        ctx,
        state.clone(),
        sink.clone(),
        Rc::downgrade(&keys),
        roots.to_vec(),
        false,
    )?;
    let dialog =
        crate::session::dialog::function(ctx, state.clone(), sink.clone(), Rc::downgrade(&keys))?;
    let notifications = crate::session::notifications::function(
        ctx,
        state.clone(),
        sink.clone(),
        Rc::downgrade(&keys),
    )?;
    let file_keys = Rc::new(crate::session::file_calls::FileKeys::new(ctx)?);
    let files = crate::session::file_calls::function(
        ctx,
        state.clone(),
        Rc::downgrade(&keys),
        Rc::downgrade(&file_keys),
        files,
    )?;
    Ok(ServiceFunctions {
        clipboard,
        linking,
        dialog,
        notifications,
        files,
        keys,
        file_keys,
    })
}
