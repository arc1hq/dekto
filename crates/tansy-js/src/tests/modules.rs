//! Host interface 5: `__tansy.modules` and `__tansy.module`, through a fake module host.
use super::*;
use crate::module::tests::{Keeping, Listing};
use tansy_module::{
    Finite, MAX_ERROR_MESSAGE_BYTES, MAX_RESULT_BYTES, Map, Module, ModuleError, Value as Native,
};

const ACK: &str = "__tansy.acknowledge({version:__tansy.startup.version});";

const FILES: Listing = Listing {
    name: "files",
    version: 3,
    functions: &["read", "write"],
};

const CLOCK: Listing = Listing {
    name: "clock",
    version: 1,
    functions: &["now"],
};

/// `read(...values)`: a call to `files.read` with `values` as its arguments.
const READ: &str =
    "(...values) => __tansy.module({module:'files',function:'read',arguments:values})";

fn with_host(source: &str, host: Arc<dyn ModuleHost>) -> Options {
    Options {
        modules: NativeModules::new([(&FILES as &dyn Module, host.clone()), (&CLOCK, host)])
            .unwrap(),
        ..options(source)
    }
}

/// Runs `source` with a host that keeps every call, and returns what it logged and kept.
fn kept(source: &str) -> (Vec<String>, Vec<ModuleCall>) {
    let host = Arc::new(Keeping::default());
    let outputs = evaluate_options(with_host(source, host.clone())).unwrap();
    let lines = console_text(&outputs)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let calls = std::mem::take(&mut *host.0.lock().unwrap());
    (lines, calls)
}

/// The script `body` after acknowledging, with `read(...values)` defined.
fn script(body: &str) -> String {
    format!("{ACK} const read = {READ}; {body}")
}

/// Logs the code of each refused call to `files.read` with each of `arguments`, JS
/// expressions for the arguments array, or "admitted".
fn codes(arguments: &[&str]) -> String {
    let calls: Vec<String> = arguments
        .iter()
        .map(|values| {
            format!(
                "() => __tansy.module({{module: 'files', function: 'read', arguments: {values}}})"
            )
        })
        .collect();
    script(&format!(
        "for (const call of [{}]) {{
            try {{ call(); console.log('admitted'); }} catch (error) {{ console.log(error.code); }}
        }}",
        calls.join(",")
    ))
}

fn number(value: f64) -> Native {
    Native::Number(Finite::new(value).unwrap())
}

fn object(members: Vec<(&str, Native)>) -> Native {
    let mut map = Map::new();
    for (key, value) in members {
        map.insert(key.to_owned(), value).unwrap();
    }
    Native::Object(map)
}

#[test]
fn the_modules_list_is_frozen_exact_data_in_registration_order() {
    let (lines, _) = kept(
        r"
        const list = __tansy.modules;
        console.log(JSON.stringify(list));
        console.log(Object.isFrozen(list),
            list.every(entry => Object.isFrozen(entry) && Object.isFrozen(entry.functions)));
        console.log(Object.keys(list[0]).join(), Array.isArray(list), list === __tansy.modules);
        console.log(Object.getOwnPropertyDescriptor(__tansy, 'modules').writable);
        ",
    );
    assert_eq!(
        lines,
        [
            r#"[{"name":"files","version":3,"functions":["read","write"]},{"name":"clock","version":1,"functions":["now"]}]"#,
            "true true",
            "name,version,functions true true",
            "false",
        ]
    );
    let outputs =
        evaluate("console.log(JSON.stringify(__tansy.modules), Object.isFrozen(__tansy.modules));")
            .unwrap();
    assert_eq!(console_text(&outputs), ["[] true"]);
}

#[test]
fn a_name_the_registry_lacks_is_no_module_before_arguments_are_read_or_anything_submitted() {
    let (lines, calls) = kept(&script(
        r#"
        const pairs = [["nothing", "read"], ["files", "now"], ["Files", "read"],
            ["files", "x".repeat(100000)], ["\ud800", "read"], ["files", ""]];
        for (const [module, name] of pairs) {
            const request = {module, function: name, get arguments() { console.log("read"); return []; }};
            try { __tansy.module(request); console.log("admitted"); }
            catch (error) { console.log(error.code, error.message, error instanceof Error); }
        }
        "#,
    ));
    assert_eq!(lines, ["no_module native module: no_module true"; 6]);
    assert!(calls.is_empty());
    let outputs = evaluate(&script(
        "try { read(); } catch (error) { console.log(error.code); }",
    ))
    .unwrap();
    assert_eq!(console_text(&outputs), ["no_module"]);
}

#[test]
fn every_value_kind_decodes_to_its_native_value() {
    let (lines, calls) = kept(&script(
        r#"
        const bare = Object.create(null); bare.z = 1; bare.a = 2;
        read(null, true, false, 7, -0, 1.5, "é😀", "",
            new Uint8Array([9, 1, 2, 3, 9]).subarray(1, 4), new Uint8Array([4, 5]).buffer,
            [1, [2, []]], {b: 1, a: {c: "d"}}, bare, JSON.parse('{"__proto__": 1}'),
            2 ** 31, -(2 ** 53), new Uint8Array(0), new ArrayBuffer(0));
        console.log("admitted");
        "#,
    ));
    assert_eq!(lines, ["admitted"]);
    let [call] = <[ModuleCall; 1]>::try_from(calls).unwrap();
    assert_eq!((call.module(), call.function()), ("files", "read"));
    let expected = vec![
        Native::Null,
        Native::Bool(true),
        Native::Bool(false),
        number(7.0),
        number(-0.0),
        number(1.5),
        Native::String("é😀".into()),
        Native::String(String::new()),
        Native::Bytes(vec![1, 2, 3]),
        Native::Bytes(vec![4, 5]),
        Native::Array(vec![
            number(1.0),
            Native::Array(vec![number(2.0), Native::Array(vec![])]),
        ]),
        object(vec![
            ("b", number(1.0)),
            ("a", object(vec![("c", Native::String("d".into()))])),
        ]),
        object(vec![("z", number(1.0)), ("a", number(2.0))]),
        object(vec![("__proto__", number(1.0))]),
        number(2_147_483_648.0),
        number(-9_007_199_254_740_992.0),
        Native::Bytes(vec![]),
        Native::Bytes(vec![]),
    ];
    let values = call.arguments().clone().into_values();
    assert_eq!(values, expected);
    let Native::Number(negative) = &values[4] else {
        panic!("not a number: {:?}", values[4]);
    };
    assert_eq!(negative.get().to_bits(), (-0.0_f64).to_bits());
    call.into_parts().reply.disarm();
}

#[test]
fn values_that_are_not_data_are_invalid_and_no_proxy_trap_runs() {
    let trap = r#"{ownKeys(){console.log("trap");return [];},getPrototypeOf(){console.log("trap");return null;},get(){console.log("trap");}}"#;
    let refused = [
        "[undefined]".to_owned(),
        "[[undefined]]".into(),
        "[[1,,3]]".into(),
        "[NaN]".into(),
        "[Infinity]".into(),
        "[-Infinity]".into(),
        "[new Int16Array(2)]".into(),
        "[new Uint8ClampedArray(2)]".into(),
        "[new DataView(new ArrayBuffer(2))]".into(),
        format!("[new Proxy({{}}, {trap})]"),
        format!("[new Proxy([], {trap})]"),
        "[new (class Thing {})()]".into(),
        "[new (class List extends Array {})()]".into(),
        "[new Date(0)]".into(),
        "[new Map()]".into(),
        "[new String('boxed')]".into(),
        "[() => 1]".into(),
        "[Symbol('s')]".into(),
        "[10n]".into(),
        "[{[Symbol('k')]: 1}]".into(),
        "[Object.defineProperty({}, 'hidden', {value: 1})]".into(),
        r#"["\ud800"]"#.into(),
        r#"[{"\udc00": 1}]"#.into(),
        "(() => { const buffer = new ArrayBuffer(2); const view = new Uint8Array(buffer); buffer.transfer(); return [view]; })()".into(),
        "(() => { const buffer = new ArrayBuffer(2); buffer.transfer(); return [buffer]; })()".into(),
    ];
    let refused: Vec<&str> = refused.iter().map(String::as_str).collect();
    let (lines, calls) = kept(&codes(&refused));
    assert_eq!(lines, vec!["invalid_argument"; refused.len()]);
    assert!(calls.is_empty());
}

#[test]
fn a_request_that_is_not_exactly_module_function_and_arguments_is_invalid() {
    let (lines, calls) = kept(&script(
        r#"
        const requests = [
            null, "files", [], () => 1,
            {module: "files", function: "read"},
            {module: "files", function: "read", arguments: [], extra: 1},
            Object.defineProperty({module: "files", function: "read", arguments: []}, "hidden", {value: 1}),
            {module: "files", function: "read", arguments: [], [Symbol("k")]: 1},
            {module: "files", function: "read", arguments: {}},
            {module: "files", function: "read", arguments: "x"},
            {module: "files", function: "read", arguments: new Proxy([], {})},
            {module: "files", function: "read", arguments: new (class Args extends Array {})()},
            new Proxy({module: "files", function: "read", arguments: []}, {}),
            {module: 1, function: "read", arguments: []},
            {module: "files", function: null, arguments: []},
        ];
        for (const request of requests) {
            try { __tansy.module(request); console.log("admitted"); }
            catch (error) { console.log(error.code); }
        }
        "#,
    ));
    assert_eq!(lines, vec!["invalid_argument"; 15]);
    assert!(calls.is_empty());
}

#[test]
fn getters_run_once_while_decoding_cannot_reenter_and_a_throwing_one_is_recoverable() {
    let (lines, calls) = kept(&script(
        r#"
        let reads = 0, inner;
        read({get a() {
            reads++;
            try { read(); inner = "admitted"; } catch (error) { inner = error.code; }
            return 5;
        }});
        console.log(reads, inner);
        try { read({get a() { throw new Error("no"); }}); } catch (error) { console.log(error.code); }
        read(1);
        console.log("again");
        "#,
    ));
    assert_eq!(lines, ["1 reentrant", "invalid_argument", "again"]);
    let values: Vec<_> = calls
        .into_iter()
        .map(|call| call.into_parts().arguments.into_values())
        .collect();
    assert_eq!(
        values,
        [vec![object(vec![("a", number(5.0))])], vec![number(1.0)]]
    );
}

#[test]
fn depth_entries_and_bytes_are_refused_one_past_their_caps() {
    const ADMITTED: &str = "admitted";
    const TOO_LARGE: &str = "too_large";
    let cases = [
        // Depth: a scalar is 0 and `[]` is 1; the argument list is no level.
        ("[nest(32)]", ADMITTED),
        ("[nest(33)]", TOO_LARGE),
        ("[nestObject(32)]", ADMITTED),
        ("[nestObject(33)]", TOO_LARGE),
        // Entries: each argument, element and member is one.
        ("new Array(65536).fill(0)", ADMITTED),
        ("new Array(65537).fill(0)", TOO_LARGE),
        ("[new Array(65535).fill(0)]", ADMITTED),
        ("[new Array(65536).fill(0)]", TOO_LARGE),
        ("[members(65535)]", ADMITTED),
        ("[members(65536)]", TOO_LARGE),
        // Bytes: the string, byte and key bytes of the whole call.
        ("['x'.repeat(1048576)]", ADMITTED),
        ("['x'.repeat(1048577)]", TOO_LARGE),
        ("['é'.repeat(524288)]", ADMITTED),
        ("['é'.repeat(524288) + 'x']", TOO_LARGE),
        ("['x'.repeat(524288), 'x'.repeat(524289)]", TOO_LARGE),
        ("[new Uint8Array(1048576)]", ADMITTED),
        ("[new Uint8Array(1048577)]", TOO_LARGE),
        ("[new ArrayBuffer(1048577)]", TOO_LARGE),
        ("[{['k'.repeat(256)]: 1}]", ADMITTED),
        ("[{['k'.repeat(257)]: 1}]", TOO_LARGE),
        ("['x'.repeat(1048573), {abc: 1}]", ADMITTED),
        ("['x'.repeat(1048573), {abcd: 1}]", TOO_LARGE),
    ];
    let expressions: Vec<&str> = cases.iter().map(|(expression, _)| *expression).collect();
    let source = format!(
        "const nest = depth => {{ let value = null; for (let i = 0; i < depth; i++) value = [value]; return value; }};
        const nestObject = depth => {{ let value = null; for (let i = 0; i < depth; i++) value = {{value}}; return value; }};
        const members = count => {{ const value = {{}}; for (let i = 0; i < count; i++) value['k' + i] = 0; return value; }};
        {}",
        codes(&expressions)
    );
    let (lines, calls) = kept(&source);
    let expected: Vec<&str> = cases.iter().map(|(_, expected)| *expected).collect();
    assert_eq!(lines, expected);
    assert_eq!(
        calls.len(),
        expected.iter().filter(|line| **line == ADMITTED).count()
    );
}

#[test]
fn a_string_past_the_cap_is_refused_before_it_is_converted() {
    // Converting 3 Mi wide code units would copy 9 MiB of UTF-8 into a heap that holds the
    // 6 MiB string with little room left, so a conversion first would stop the session for
    // heap exhaustion instead of refusing the call.
    let options = Options {
        limits: Limits {
            memory_bytes: 14 * 1024 * 1024,
            ..Limits::default()
        },
        ..with_host(
            &script(
                r"
                const wide = '一'.repeat(3 * 1024 * 1024);
                try { read(wide); } catch (error) { console.log(error.code); }
                console.log('alive');
                ",
            ),
            Arc::new(Keeping::default()),
        )
    };
    let outputs = evaluate_options(options).unwrap();
    assert_eq!(console_text(&outputs), ["too_large", "alive"]);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::Shutdown)))
    );
}

#[test]
fn each_module_s_calls_reach_only_the_host_registered_with_it() {
    let files = Arc::new(Keeping::default());
    let clock = Arc::new(Keeping::default());
    let files_host: Arc<dyn ModuleHost> = files.clone();
    let clock_host: Arc<dyn ModuleHost> = clock.clone();
    let options = Options {
        modules: NativeModules::new([(&FILES as &dyn Module, files_host), (&CLOCK, clock_host)])
            .unwrap(),
        ..options(&script(
            "read(1); __tansy.module({module:'clock', function:'now', arguments:[]}); read(2);",
        ))
    };
    evaluate_options(options).unwrap();
    let received = |host: &Keeping| -> Vec<(&str, &str)> {
        host.0
            .lock()
            .unwrap()
            .iter()
            .map(|call| (call.module(), call.function()))
            .collect()
    };
    assert_eq!(received(&files), [("files", "read"), ("files", "read")]);
    assert_eq!(received(&clock), [("clock", "now")]);
}

/// A host that keeps at most `capacity` calls and hands back the rest as busy.
struct Bounded {
    calls: Mutex<Vec<ModuleCall>>,
    capacity: usize,
}

impl ModuleHost for Bounded {
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        let mut calls = self.calls.lock().unwrap();
        if calls.len() == self.capacity {
            return Err(Busy(call));
        }
        calls.push(call);
        Ok(())
    }
}

#[test]
fn a_full_host_queue_is_busy_and_a_later_call_is_admitted_again() {
    let host = Arc::new(Bounded {
        calls: Mutex::default(),
        capacity: 1,
    });
    let mut running = Running::start(with_host(
        &script(
            r"
            read('first').then(value => console.log('first', value));
            try { read('second'); } catch (error) { console.log(error.code); }
            ",
        ),
        host.clone(),
    ));
    assert_eq!(running.settled(), ["busy"]);
    let call = host.calls.lock().unwrap().pop().unwrap();
    assert_eq!(
        call.arguments().clone().into_values(),
        [Native::String("first".into())]
    );
    call.into_parts().reply.complete(Ok(number(1.0)));
    assert_eq!(running.settled(), ["first 1"]);
    running.stop();
}

#[test]
fn at_most_max_pending_calls_are_in_flight_and_settling_one_admits_another() {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_host(
        &script(
            r"
            let admitted = 0;
            for (let i = 0; i < 256; i++) {
                read(i).then(value => {
                    console.log('settled', value);
                    read('next'); console.log('admitted again');
                });
                admitted++;
            }
            try {
                __tansy.module({module: 'files', function: 'read',
                    get arguments() { console.log('read'); return []; }});
            } catch (error) { console.log(admitted, error.code); }
            ",
        ),
        host.clone(),
    ));
    assert_eq!(tansy_module::MAX_PENDING_CALLS, 256);
    assert_eq!(running.settled(), ["256 busy"]);
    let call = host.0.lock().unwrap().remove(0);
    call.into_parts().reply.complete(Ok(Native::Null));
    assert_eq!(running.settled(), ["settled null", "admitted again"]);
    assert_eq!(host.0.lock().unwrap().len(), 256);
    running.stop();
}

#[test]
fn replies_settle_in_completion_order() {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_host(
        &script(
            "for (const name of ['a', 'b', 'c']) read(name).then(value => console.log(value));",
        ),
        host.clone(),
    ));
    let mut calls = std::mem::take(&mut *host.0.lock().unwrap());
    let reply = |call: ModuleCall| {
        let parts = call.into_parts();
        let values = parts.arguments.into_values();
        parts.reply.complete(Ok(values[0].clone()));
    };
    reply(calls.remove(2));
    reply(calls.remove(0));
    reply(calls.remove(0));
    assert_eq!(running.settled(), ["c", "a", "b"]);
    running.stop();
}

/// A host that completes every call at once, on the JS thread, with its arguments.
struct Echo;

impl ModuleHost for Echo {
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        let parts = call.into_parts();
        parts
            .reply
            .complete(Ok(Native::Array(parts.arguments.into_values())));
        Ok(())
    }
}

/// A host that posts a new update status, then completes the call at once with its
/// arguments, on the JS thread.
struct PostingEcho(UpdateFeed);

impl ModuleHost for PostingEcho {
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        let status = UpdateStatus::new(
            RunningPackage {
                kind: PackageKind::Stored,
                sequence: 2,
                trial: false,
            },
            None,
            UpdateCheck::NothingNewer,
        )
        .unwrap();
        self.0.post(status).unwrap();
        Echo.submit(call)
    }
}

#[test]
fn module_replies_take_one_native_turn_each_after_updates_and_before_events() {
    let source = script(
        r"
        __tansy.listen({event(event) { console.log(event.kind); }, fatal() {}});
        __tansy.listenUpdates(status => console.log('status', status.check));
        read('a').then(([value]) => console.log(value));
        read('b').then(([value]) => console.log(value));
        console.log('script');
        ",
    );
    let feed = UpdateFeed::default();
    let press = Event {
        node: tansy_core::NodeId::new(1).unwrap(),
        kind: tansy_core::EventKind::Press,
    };
    let inbox = transport::Inbox::with_updates(1024, feed.clone());
    let (outputs, _) = manual_inbox(
        with_host(&source, Arc::new(PostingEcho(feed))),
        inbox,
        vec![Step::Post(press)],
    )
    .unwrap();
    assert_eq!(
        console_text(&outputs),
        ["script", "status nothing_newer", "a", "press", "b"]
    );
}

/// What JS logs when its one call to `files.read` is completed by `complete`.
fn settle_one(complete: impl FnOnce(ModuleCall)) -> Vec<String> {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_host(
        &script(
            r"
            read().then(
                value => console.log('value', typeof value === 'string' ? value.length : value),
                error => console.log(error.code, error.reason, error.message.length,
                    Object.keys(error).join(), error instanceof Error));
            ",
        ),
        host.clone(),
    ));
    let call = host.0.lock().unwrap().pop().unwrap();
    complete(call);
    let lines = running.settled();
    running.stop();
    lines
}

#[test]
fn a_result_within_the_result_budget_resolves_and_one_past_it_is_too_large() {
    let at_cap = settle_one(|call| {
        call.into_parts()
            .reply
            .complete(Ok(Native::String("x".repeat(MAX_RESULT_BYTES))));
    });
    assert_eq!(at_cap, [format!("value {MAX_RESULT_BYTES}")]);
    let past = settle_one(|call| {
        call.into_parts()
            .reply
            .complete(Ok(Native::String("x".repeat(MAX_RESULT_BYTES + 1))));
    });
    assert_eq!(past, ["too_large undefined 19 message,code true"]);
}

#[test]
fn a_module_error_rejects_module_failed_with_its_code_as_reason_and_its_cut_message() {
    let lines = settle_one(|call| {
        call.into_parts().reply.complete(Err(ModuleError::new(
            "io",
            "é".repeat(MAX_ERROR_MESSAGE_BYTES),
        )));
    });
    assert_eq!(
        lines,
        [format!(
            "module_failed io {} message,code,reason true",
            MAX_ERROR_MESSAGE_BYTES / 2
        )]
    );
}

#[test]
fn a_crash_or_a_lost_reply_rejects_module_crashed() {
    let expected = ["module_crashed undefined 29 message,code true"];
    assert_eq!(
        settle_one(|call| call.into_parts().reply.crashed()),
        expected
    );
    assert_eq!(settle_one(drop), expected);
}

#[test]
fn a_result_reaches_js_as_own_data_of_every_kind() {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_host(
        &script(
            r"
            const setter = {set() { console.log('setter'); }, configurable: true};
            Object.defineProperty(Object.prototype, 'x', setter);
            Object.defineProperty(Array.prototype, '0', setter);
            read().then(value => {
                // The engine's own JSON and Array code would run the setters; take them away.
                delete Object.prototype.x;
                delete Array.prototype[0];
                console.log(Object.keys(value).join());
                console.log(Object.is(value.negative, -0), value.bytes instanceof Uint8Array,
                    Array.from(value.bytes).join());
                console.log(JSON.stringify([value.x, value.list, value.nothing, value.yes]));
                console.log(Object.hasOwn(value, '__proto__'), value.__proto__ === 1,
                    Object.getPrototypeOf(value) === Object.prototype,
                    Object.hasOwn(value.list, 0), Array.isArray(value.list));
            });
            ",
        ),
        host.clone(),
    ));
    let result = object(vec![
        ("x", Native::String("own".into())),
        ("negative", number(-0.0)),
        ("bytes", Native::Bytes(vec![0, 7, 255])),
        (
            "list",
            Native::Array(vec![number(1.5), Native::Array(vec![])]),
        ),
        ("nothing", Native::Null),
        ("yes", Native::Bool(true)),
        ("__proto__", number(1.0)),
    ]);
    let call = host.0.lock().unwrap().pop().unwrap();
    call.into_parts().reply.complete(Ok(result));
    assert_eq!(
        running.settled(),
        [
            "x,negative,bytes,list,nothing,yes,__proto__",
            "true true 0,7,255",
            r#"["own",[1.5,[]],null,true]"#,
            "true true true true true",
        ]
    );
    running.stop();
}

#[test]
fn a_reply_for_an_ended_session_is_dropped() {
    let host = Arc::new(Keeping::default());
    let running = Running::start(with_host(&script("read();"), host.clone()));
    let call = host.0.lock().unwrap().pop().unwrap();
    running.stop();
    call.into_parts().reply.complete(Ok(Native::Null));
}

#[test]
fn calls_need_an_acknowledged_running_session() {
    let (lines, calls) = kept(&format!(
        r"
        const read = {READ};
        try {{ read(); }} catch (error) {{ console.log(error.code); }}
        {ACK}
        try {{ __tansy.commit({{version: 0, ops: 7}}); }} catch (_) {{}}
        try {{ read(); }} catch (error) {{ console.log(error.code); }}
        "
    ));
    assert_eq!(lines, ["not_ready", "stopped"]);
    assert!(calls.is_empty());
}

#[test]
fn encoding_a_result_the_heap_cannot_hold_stops_the_session_as_exhausted() {
    let host = Arc::new(Keeping::default());
    let (sender, outputs) = mpsc::channel();
    let limit = 8 * 1024 * 1024;
    let handle = spawn(
        Options {
            limits: Limits {
                memory_bytes: limit,
                ..Limits::default()
            },
            ..with_host(
                &script("read().catch(() => console.log('rejected'));"),
                host.clone(),
            )
        },
        move |output| {
            let _ = sender.send(output);
        },
    )
    .unwrap();
    loop {
        if matches!(outputs.recv().unwrap(), Output::Ready) {
            break;
        }
    }
    let call = host.0.lock().unwrap().pop().unwrap();
    call.into_parts()
        .reply
        .complete(Ok(Native::String("\u{4e00}".repeat(4 * 1024 * 1024))));
    let reason = loop {
        match outputs.recv().unwrap() {
            Output::Stopped(reason) => break reason,
            Output::Console { text, .. } => panic!("JS ran on: {text}"),
            _ => {}
        }
    };
    handle.join().unwrap();
    assert_eq!(reason, StopReason::OutOfMemory { limit_bytes: limit });
}

#[test]
fn a_completion_wakes_parked_js_without_any_other_message() {
    let host = Arc::new(Keeping::default());
    let mut running = Running::start(with_host(
        &script("read().then(value => console.log('woken', value));"),
        host.clone(),
    ));
    // Parked and quiescent: only the reply's own wake can make it run again.
    assert_eq!(running.settled(), Vec::<String>::new());
    let call = host.0.lock().unwrap().pop().unwrap();
    call.into_parts().reply.complete(Ok(Native::Bool(true)));
    let line = loop {
        if let Output::Console { text, .. } = running
            .outputs
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
        {
            break text;
        }
    };
    assert_eq!(line, "woken true");
    running.stop();
}
