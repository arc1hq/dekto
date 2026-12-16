//! Who still holds a response, against a real engine without a JS thread and with the
//! engine's own collection switched off: what is freed here is freed by reference counts,
//! unless a test collects.

use std::sync::atomic::AtomicUsize;

use rquickjs::Runtime;

use super::*;
use crate::http::tests::{ByHand, Lease, Told, head, last, more};
use crate::{Context, HttpBody, Limits, NativeHttp, Reserve, ReserveGuard};

/// One session's request primitive, as `send` and `cancel`, and `log`, whose arguments
/// [`Engine::run`] returns.
struct Engine {
    runtime: Runtime,
    context: Context,
    state: Rc<Session>,
    host: Arc<ByHand>,
    leases: Arc<AtomicUsize>,
}

/// `get(...)`: sends a GET and gives the promise of its head.
const SETUP: &str = "
    const lines = [];
    const log = (...values) => { lines.push(values.join(' ')); };
    const get = () => send(
        {url: 'https://example.test/', method: 'GET', headers: [], body: null, redirect: 'follow'},
    )[1];
";

/// What `web.js` takes from `host.js`, which needs a JS thread.
const HOST: &str = "
    globalThis.setTimeout = () => {};
    globalThis.performance = {now: () => 0};
";

/// Runs `test` with an engine whose session takes requests.
fn with_engine(test: impl FnOnce(&Engine)) {
    with_engine_and(|_, _, _| (), test);
}

/// [`with_engine`] with `fetch` and the other web globals too.
fn with_fetch(test: impl FnOnce(&Engine)) {
    with_engine_and(
        |ctx, state, http| {
            ctx.eval::<(), _>(HOST).unwrap();
            let sockets = crate::NativeSockets::default();
            crate::host::web_globals(ctx, state, http, &sockets, crate::web::random::system)
                .unwrap()
        },
        test,
    );
}

/// [`with_engine`] after `install`, whose result lives as long as the engine does.
fn with_engine_and<Kept>(
    install: impl FnOnce(&Ctx<'_>, &Rc<Session>, &NativeHttp) -> Kept,
    test: impl FnOnce(&Engine),
) {
    let runtime = Runtime::new().unwrap();
    runtime.set_gc_threshold(usize::MAX);
    let memory_bytes = Limits::default().memory_bytes;
    runtime.set_memory_limit(memory_bytes);
    let context = Context::full(&runtime).unwrap();
    let reserve = Rc::new(Reserve::arm(&context, memory_bytes).unwrap());
    let _guard = ReserveGuard(&reserve);
    let state = Rc::new(Session::new(
        memory_bytes,
        Arc::default(),
        reserve.clone(),
        Arc::default(),
    ));
    *state.phase.borrow_mut() = Phase::Running;
    let host = Arc::new(ByHand::default());
    let (keys, kept) = context.with(|ctx| {
        let http = NativeHttp::new(host.clone());
        let kept = install(&ctx, &state, &http);
        let HttpFunctions { send, cancel, keys } = functions(&ctx, &state, &http).unwrap();
        ctx.globals().set("send", send).unwrap();
        ctx.globals().set("cancel", cancel).unwrap();
        ctx.eval::<(), _>(SETUP).unwrap();
        (keys, kept)
    });
    let engine = Engine {
        runtime: runtime.clone(),
        context: context.clone(),
        state,
        host,
        leases: Arc::default(),
    };
    test(&engine);
    // The engine goes last, with every handle to it gone.
    engine.state.clear_services();
    drop(engine);
    drop((keys, kept));
}

impl Engine {
    /// Runs `source` and every job after it, and returns the lines logged.
    fn run(&self, source: &str) -> Vec<String> {
        self.context
            .with(|ctx| ctx.eval::<(), _>(source.to_owned()).unwrap());
        self.jobs()
    }

    fn jobs(&self) -> Vec<String> {
        while self.runtime.execute_pending_job().unwrap() {}
        self.context
            .with(|ctx| ctx.eval::<Vec<String>, _>("lines.splice(0)").unwrap())
    }

    /// One HTTP turn and the jobs after it.
    fn turn(&self) -> Vec<String> {
        self.context
            .with(|ctx| self.state.deliver_http(&ctx).unwrap());
        self.jobs()
    }

    /// Sends a request with `source` and has its head delivered, with the lines logged.
    fn head(&self, source: &str) -> (HttpBody, Arc<Told>, Vec<String>) {
        assert_eq!(self.run(source), Vec::<String>::new());
        let (reply, told) = self.host.only();
        let body = reply.head(head(200));
        (body, told, self.turn())
    }

    fn lease(&self) -> Box<dyn Send> {
        Box::new(Lease(self.leases.clone()))
    }

    /// How many leases were given back since the last call.
    fn returned(&self) -> usize {
        self.leases.swap(0, Ordering::SeqCst)
    }

    /// How many requests JS waits for.
    fn entries(&self) -> usize {
        self.state.http.entries.borrow().len()
    }
}

#[test]
fn a_dropped_response_frees_its_connection_without_a_collection() {
    with_engine(|engine| {
        for source in [
            "get().then(response => { log(response.status); });",
            // What its promises held goes with the function.
            "(async () => { const response = await get(); log(response.status); })();",
            "(async () => {
                const {status, read, whole} = await get();
                log(status, typeof read, whole instanceof Promise);
            })();",
            // Kept, then let go of.
            "let kept = get().then(response => { kept = response; log(response.status); });",
        ] {
            let (body, told, lines) = engine.head(source);
            assert!(lines[0].starts_with("200"), "{source}: {lines:?}");
            if source.contains("kept") {
                assert_eq!(told.cancels(), 0);
                engine.run("kept = null;");
            }
            assert_eq!(told.cancels(), 1, "{source}");
            // The entry holds engine handles, so it waits for a turn or a request.
            assert_eq!(engine.entries(), 1, "{source}");
            assert_eq!(engine.turn(), Vec::<String>::new());
            assert_eq!(engine.entries(), 0, "{source}");
            // The connection's end finds nobody.
            body.fail(HttpError::Timeout);
            assert!(!engine.state.http.lane.ready());
            assert_eq!(told.cancels(), 1, "{source}");
        }
    });
}

/// What [`a_dropped_response_frees_its_connection_without_a_collection`] rests on: while
/// something refers to it, a response keeps its connection.
#[test]
fn a_response_in_a_cycle_is_cancelled_by_the_collection_and_removed_by_the_next_request() {
    with_engine(|engine| {
        let (_body, told, _) = engine
            .head("get().then(response => { const cycle = {response}; cycle.itself = cycle; });");
        assert_eq!(told.cancels(), 0);
        engine.runtime.run_gc();
        // The drop ran inside the collection: only the request was cancelled.
        assert_eq!(told.cancels(), 1);
        assert_eq!(engine.entries(), 1);
        engine.run("get().then(() => {});");
        assert_eq!(engine.entries(), 1);
        let (_reply, next) = engine.host.only();
        assert_eq!((told.cancels(), next.cancels()), (1, 0));
        assert!(engine.state.http.released.borrow().is_empty());
    });
}

/// A response freed while another's entry is: both go before a request is counted.
#[test]
fn freeing_one_response_frees_those_that_only_it_held() {
    with_engine(|engine| {
        let (_first_body, first, _) =
            engine.head("let first = get().then(response => { first = response; });");
        let (_second_body, second, _) = engine.head(
            "get().then(second => {
                const {whole} = first;
                // Only the first one's entry can settle it, so only that holds the second.
                whole.then(() => log(second.status));
            });",
        );
        engine.run("first = null;");
        assert_eq!((first.cancels(), second.cancels()), (1, 0));
        assert_eq!(engine.entries(), 2);
        assert_eq!(engine.turn(), Vec::<String>::new());
        assert_eq!((first.cancels(), second.cancels()), (1, 1));
        assert_eq!(engine.entries(), 0);
    });
}

/// A way for a request to end from the JS side, and its name.
type Ending = (&'static str, fn(&Engine));

#[test]
fn a_lease_is_given_back_exactly_once_on_every_ending() {
    const READ: &str = "let response; get().then(head => {
        response = head;
        response.read(false).then(part => log(part.end), error => log(error.code));
    });";
    // What waits when the ending comes is dropped with it, never delivered.
    let endings: [Ending; 4] = [
        ("cancel", |engine| {
            assert_eq!(engine.run("log(cancel(1));"), ["true"]);
        }),
        ("dropped", |engine| {
            engine.run("response = undefined;");
            assert_eq!(engine.returned(), 0);
            assert_eq!(engine.turn(), Vec::<String>::new());
        }),
        ("session end", |engine| engine.state.clear_services()),
        ("shutdown", |engine| engine.state.http.lane.close()),
    ];
    for (name, end) in endings {
        for piece in [more(b"one"), last(b"one")] {
            with_engine(|engine| {
                let (mut body, told, _) = engine.head(READ);
                assert_eq!(told.asks(), [BodyDemand::Next]);
                body.part(piece.clone(), engine.lease());
                assert_eq!(engine.returned(), 0, "{name}");
                end(engine);
                assert_eq!(engine.returned(), 1, "{name}");
                // The client has not noticed yet.
                body.part(last(b"two"), engine.lease());
                drop(body);
                assert_eq!(engine.returned(), 1, "{name}");
                assert_eq!(engine.turn(), Vec::<String>::new(), "{name}");
                engine.state.clear_services();
                assert_eq!(engine.returned(), 0, "{name}");
                assert_eq!(told.cancels(), 1, "{name}");
            });
        }
    }
    // Taken by JS.
    with_engine(|engine| {
        let (mut body, told, _) = engine.head(READ);
        body.part(more(b"one"), engine.lease());
        assert_eq!(engine.turn(), ["false"]);
        assert_eq!(engine.returned(), 1);
        assert_eq!(
            engine.run("response.read(false).then(part => log(part.end));"),
            Vec::<String>::new()
        );
        body.part(last(b""), engine.lease());
        assert_eq!(engine.turn(), ["true"]);
        drop(body);
        engine.run("response = undefined;");
        engine.state.clear_services();
        assert_eq!(engine.returned(), 1);
        // It ended by itself.
        assert_eq!(told.cancels(), 0);
    });
}

/// The bytes are gone from native before JS reacts, so its reaction can send the next
/// request against them.
#[test]
fn a_part_is_copied_and_its_lease_given_back_before_js_sees_it() {
    with_engine(|engine| {
        let (mut body, _, _) = engine.head(
            "let copied, held;
             get().then(response => {
                held = response;
                copied = response.read(true).then(part => new Uint8Array(part.bytes));
             });",
        );
        body.part(last(b"abc"), engine.lease());
        engine
            .context
            .with(|ctx| engine.state.deliver_http(&ctx).unwrap());
        assert_eq!(engine.returned(), 1);
        assert_eq!(
            engine.run("copied.then(bytes => log(bytes));"),
            ["97,98,99"]
        );
    });
}

/// The response was never made, so nothing can let go of it later.
#[test]
fn a_head_that_does_not_fit_the_heap_cancels_its_request() {
    with_engine(|engine| {
        engine.run("get();");
        let (reply, told) = engine.host.only();
        let _body = reply.head(head(200));
        engine.runtime.set_memory_limit(1);
        engine
            .context
            .with(|ctx| engine.state.deliver_http(&ctx))
            .unwrap_err();
        engine.runtime.set_memory_limit(usize::MAX);
        assert_eq!(told.cancels(), 1);
        assert_eq!(engine.entries(), 0);
    });
}

/// `open(then)`: fetches with `signal`, which the whole app shares, and gives `then` the
/// response.
const OPEN: &str = "
    const controller = new AbortController();
    const {signal} = controller;
    const open = then => { fetch('https://example.test/', {signal}).then(then); };
";

/// Nothing an app does without a stream object may wait for a collection: not while the
/// signal lives on, and not when the app made the request with one that follows it.
#[test]
fn a_dropped_fetch_response_is_cancelled_without_a_collection_though_its_signal_lives_on() {
    for source in [
        "open(response => { log(response.status); });",
        "(async () => { const {status} = await fetch('https://example.test/', {signal}); log(status); })();",
        "{
            const request = new Request('https://example.test/', {signal: AbortSignal.any([signal])});
            fetch(request).then(({status}) => { log(status); });
        }",
        "open(response => { response.bodyUsed; response.headers.get('a'); log(response.status); });",
    ] {
        with_fetch(|engine| {
            engine.run(OPEN);
            let (_body, told, lines) = engine.head(source);
            assert_eq!(lines, ["200"], "{source}");
            assert_eq!(told.cancels(), 1, "{source}");
            assert_eq!(engine.run("log(signal.aborted);"), ["false"]);
        });
    }
}

#[test]
fn a_body_that_is_awaited_keeps_its_request_though_the_response_is_dropped() {
    for (source, expected) in [
        ("open(response => { response.text().then(log); });", "all"),
        (
            "open(response => { response.body.getReader().read()
                .then(({value}) => { log(value.length); }); });",
            "3",
        ),
    ] {
        with_fetch(|engine| {
            engine.run(OPEN);
            let (mut body, told, lines) = engine.head(source);
            assert_eq!(lines, Vec::<String>::new());
            engine.runtime.run_gc();
            assert_eq!(told.cancels(), 0, "{source}");
            body.part(last(b"all"), engine.lease());
            assert_eq!(engine.turn(), [expected]);
            assert_eq!(told.cancels(), 0, "{source}");
        });
    }
}

/// The rest of the body is not wanted once its reader has failed or stopped, and a signal
/// that lives on keeps nothing of the body it could have ended.
#[test]
fn a_body_read_to_its_end_leaves_nothing_with_the_signal() {
    with_fetch(|engine| {
        engine.run(OPEN);
        let used = || {
            engine.runtime.run_gc();
            engine.runtime.memory_usage().memory_used_size
        };
        let round = || {
            let (mut body, _, _) = engine.head("open(response => { response.text().then(log); });");
            body.part(last(b"all"), engine.lease());
            assert_eq!(engine.turn(), ["all"]);
        };
        for _ in 0..50 {
            round();
        }
        let before = used();
        for _ in 0..400 {
            round();
        }
        let after = used();
        // The signal prunes what is gone when its list has doubled, so a few links may wait.
        assert!(after - before < 20_000, "{before} -> {after}");
    });
}

/// Not only cancelled: what native keeps for it goes too, with no request or arrival after it.
#[test]
fn giving_a_body_up_forgets_its_request_at_once() {
    for (then, step) in [
        ("response.text().catch(log);", "controller.abort('why');"),
        (
            "globalThis.body = response.body;",
            "controller.abort('why');",
        ),
        (
            "globalThis.body = response.body;",
            "body.cancel().then(() => { log('why'); });",
        ),
    ] {
        with_fetch(|engine| {
            engine.run(OPEN);
            let (_body, told, _) = engine.head(&format!(
                "open(response => {{ globalThis.held = response; {then} }});"
            ));
            assert_eq!((engine.entries(), told.cancels()), (1, 0), "{then}");
            engine.run(step);
            assert_eq!((engine.entries(), told.cancels()), (0, 1), "{then} {step}");
        });
    }
}

/// More than an app can have in flight, so each one has to be let go of for the next to be
/// sent, with no collection to help.
#[test]
fn a_thousand_dropped_responses_leave_nothing_with_the_signal_they_shared() {
    with_fetch(|engine| {
        engine.run(OPEN);
        let mut after_first = 0;
        for round in 0..1000 {
            let (_body, told, lines) = engine.head("open(({status}) => { log(status); });");
            assert_eq!(lines, ["200"], "{round}");
            assert_eq!(told.cancels(), 1, "{round}");
            if round == 99 {
                after_first = engine.runtime.memory_usage().memory_used_size;
            }
        }
        let used = engine.runtime.memory_usage().memory_used_size;
        // A response is over a kilobyte, and the signal alone could keep 900 of them.
        assert!(used - after_first < 100_000, "{after_first} -> {used}");
        assert_eq!(
            engine.run("controller.abort(); log(signal.aborted);"),
            ["true"]
        );
    });
}

/// The streams of an app that drops them are in reference cycles, so those wait.
#[test]
fn a_dropped_stream_is_cancelled_by_the_next_collection() {
    with_fetch(|engine| {
        engine.run(OPEN);
        let (_body, told, _) = engine.head("open(response => { response.body; });");
        assert_eq!(told.cancels(), 0);
        engine.runtime.run_gc();
        assert_eq!(told.cancels(), 1);
    });
}
