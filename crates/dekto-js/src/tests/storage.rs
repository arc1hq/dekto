//! `__dekto.storage`: every op through a real store handle, admission, hostile requests,
//! budgets checked before conversion, refusals that change nothing, and heap exhaustion.

use super::headroom::with_headroom;
use super::*;
use crate::session::{ServiceKeys, storage::function as storage_member};
use dekto_storage::{MAX_CALL_BYTES, MAX_ENTRIES, MAX_STORE_BYTES, Map, Storage};
use serde_json::{Value as Json, json};
use std::fmt::Write as _;

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

/// `code(request)` logs nothing and returns what `storage(request)` returned, or the
/// thrown code.
const CODE: &str = "
    const code = (request) => {
      try { return storage(request); } catch (error) { return 'code:' + error.code; }
    };
";

/// Binds `storage` to the member and declares `log(value)`, which logs `value` as JSON.
/// A test's source runs after it and [`CODE`].
const PRELUDE: &str = "
    const storage = __dekto.storage;
    const log = (value) => console.log(JSON.stringify(value === undefined ? 'undefined' : value));
";

/// Runs `source` after [`PRELUDE`] and [`CODE`] over `storage` with a heap of
/// `memory_bytes`, and returns what it logged and why the run ended.
fn run_over(
    source: &str,
    storage: &Storage,
    memory_bytes: usize,
) -> Result<(Vec<String>, StopReason), Box<dyn StdError>> {
    let mut options = options(&format!("{PRELUDE}{CODE}{source}"));
    options.storage = storage.clone();
    options.limits.memory_bytes = memory_bytes;
    let (outputs, reason) = manual_options(options, Vec::new())?;
    Ok((logged(&outputs), reason))
}

/// The heap a [`run_with_headroom`] body has beyond its measured input: room for a call's
/// small allocations and the engine's errors, none for a copy of several MiB.
const HEADROOM: usize = 4 * 1024 * 1024;

/// What a [`run_with_headroom`] body returned, through JSON, or `"out of memory"` when the
/// engine's heap exhaustion escaped it, and why its session stopped.
struct Edge {
    returned: Result<Json, String>,
    reason: StopReason,
}

/// Calls the member as the session builds it over `storage`, at the edge of the heap:
/// `setup`, after [`CODE`], runs in a bare engine with no heap limit, then `body`, which
/// sees what `setup` declares, runs with the limit set to the heap the engine accounts
/// plus [`HEADROOM`] ([`with_headroom`]). A fixed heap sized to fit the input exactly does
/// not always fit it, so the session's own limit cannot test this.
///
/// The session reports `Limits::default().memory_bytes` as its limit when it stops; the
/// engine's limit is the measured one.
fn run_with_headroom(
    setup: &str,
    body: &str,
    storage: &Storage,
) -> Result<Edge, Box<dyn StdError>> {
    let source = format!(
        "(storage) => {{
            {CODE}
            {setup}
            return () => JSON.stringify((() => {{ {body} }})());
        }}"
    );
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    let memory_bytes = Limits::default().memory_bytes;
    let reserve = Rc::new(Reserve::arm(&context, memory_bytes)?);
    let _guard = ReserveGuard(&reserve);
    let state = Rc::new(Session::new(
        memory_bytes,
        Arc::default(),
        reserve.clone(),
        Arc::default(),
    ));
    let (keys, returned) = with_headroom(
        &runtime,
        &context,
        |ctx| {
            let keys = Rc::new(ServiceKeys::new(ctx)?);
            let member = storage_member(ctx, state.clone(), Rc::downgrade(&keys), storage.clone())?;
            let function: Function = ctx.eval(source)?;
            let attempt: Function = function.call((member,))?;
            Ok((keys, Persistent::save(ctx, attempt)))
        },
        HEADROOM,
        |ctx, (keys, attempt)| {
            let returned = attempt
                .restore(ctx)
                .and_then(|attempt| attempt.call::<_, String>(()))
                .map_err(|error| {
                    let thrown = ctx.catch();
                    if crate::diagnostics::out_of_memory(ctx, &thrown) {
                        "out of memory".to_owned()
                    } else {
                        format!("{error}: {thrown:?}")
                    }
                });
            (keys, returned)
        },
    )?;
    // The keys go before the runtime, as the session drops them.
    drop(keys);
    Ok(Edge {
        returned: returned
            .and_then(|json| serde_json::from_str(&json).map_err(|error| error.to_string())),
        reason: state.reason(),
    })
}

/// [`run_over`] with the default heap, for a run that must end only by shutting down.
fn lines_over(source: &str, storage: &Storage) -> Result<Vec<String>, Box<dyn StdError>> {
    let (lines, reason) = run_over(source, storage, Limits::default().memory_bytes)?;
    assert_eq!(reason, StopReason::Shutdown, "{lines:?}");
    Ok(lines)
}

/// What a run logged, and each uncaught exception as `uncaught: <message>`.
fn logged(outputs: &[Output]) -> Vec<String> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Console { text, .. } => Some(text.clone()),
            Output::Exception { message, .. } => Some(format!("uncaught: {message}")),
            _ => None,
        })
        .collect()
}

fn map(entries: &[(&str, &str)]) -> Map {
    entries
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect()
}

/// Every key and value in `storage`, read through its own handle.
fn contents(storage: &Storage) -> Vec<(String, String)> {
    let keys = storage.keys(|| false).unwrap();
    let values = storage.get(&keys, || false).unwrap();
    keys.iter()
        .zip(values)
        .map(|(key, value)| (key.to_string(), value.unwrap().to_string()))
        .collect()
}

#[test]
fn every_op_round_trips_through_a_persistent_and_a_memory_store() -> TestResult {
    for (storage, persistent) in [
        (Storage::persistent(Map::new()), true),
        (Options::memory_storage(), false),
    ] {
        let lines = lines_over(
            r#"
            log(storage({op: "persistent"}));
            log(storage({op: "set", keys: ["b", "a", "", "\0", "\u{1F600}", "d", "d"],
                         values: ["2", "1", "empty", "nul", "astral", "first", "last"]}));
            log(storage({op: "keys"}));
            log(storage({op: "get", keys: ["a", "missing", "a", "", "\0", "\u{1F600}", "d"]}));
            log(storage({op: "remove", keys: ["a", "missing"]}));
            log(storage({op: "get", keys: ["a", "b"]}));
            log(storage({op: "get", keys: []}));
            log(storage({op: "set", keys: [], values: []}));
            log(storage({op: "clear"}));
            log(storage({op: "keys"}));
            log(storage({op: "set", keys: ["kept"], values: ["value"]}));
            "#,
            &storage,
        )?;
        assert_eq!(
            lines,
            [
                persistent.to_string().as_str(),
                r#""undefined""#,
                r#"["","\u0000","a","b","d","😀"]"#,
                r#"["1",null,"1","empty","nul","astral","last"]"#,
                r#""undefined""#,
                r#"[null,"2"]"#,
                "[]",
                r#""undefined""#,
                r#""undefined""#,
                "[]",
                r#""undefined""#,
            ],
            "persistent: {persistent}"
        );
        // The bundle changed the store the runner holds, not a copy of it.
        assert_eq!(contents(&storage), [("kept".into(), "value".into())]);
        assert_eq!(storage.is_persistent(), persistent);
        // A persistent store records every change for its writer; a memory one records none.
        assert_eq!(storage.take().is_empty(), !persistent);
    }
    Ok(())
}

#[test]
fn a_bundle_reads_before_it_acknowledges_and_after() -> TestResult {
    let storage = Storage::persistent(map(&[("count", "3")]));
    let lines = lines_over(
        &format!(
            r#"
            log(storage({{op: "get", keys: ["count"]}}));
            storage({{op: "set", keys: ["count"], values: ["4"]}});
            {ACK}
            log(storage({{op: "get", keys: ["count"]}}));
            "#
        ),
        &storage,
    )?;
    assert_eq!(lines, [r#"["3"]"#, r#"["4"]"#]);
    Ok(())
}

#[test]
fn results_are_new_arrays_of_own_data() -> TestResult {
    let storage = Storage::persistent(map(&[("a", "1"), ("b", "2")]));
    let lines = lines_over(
        r#"
        // A setter on the prototype would intercept an assignment, never a definition.
        for (const index of [0, 1])
          Object.defineProperty(Array.prototype, index, {
            set() { throw new Error("setter ran"); }, configurable: true,
          });
        let first, second, keys, failure = null;
        try {
          first = storage({op: "get", keys: ["a", "missing"]});
          second = storage({op: "get", keys: ["a", "missing"]});
          keys = storage({op: "keys"});
        } catch (error) {
          failure = String(error);
        }
        // Logging itself would run the setters.
        for (const index of [0, 1]) delete Array.prototype[index];
        log(failure);
        const own = (array, index) => Object.getOwnPropertyDescriptor(array, index);
        log([Array.isArray(first), first !== second, own(first, 0).value, own(first, 1).value,
             own(first, 0).enumerable && own(first, 0).writable, own(keys, 1).value,
             Object.getPrototypeOf(keys) === Array.prototype]);
        "#,
        &storage,
    )?;
    assert_eq!(lines, ["null", r#"[true,true,"1",null,true,"b",true]"#]);
    Ok(())
}

/// Requests native must refuse, each as a JS expression and the code it throws.
const HOSTILE: &[(&str, &str)] = &[
    // Not a request object.
    ("storage()", "invalid_argument"),
    ("storage(null)", "invalid_argument"),
    (r#"storage("keys")"#, "invalid_argument"),
    ("storage(7)", "invalid_argument"),
    (r#"storage([{op: "keys"}])"#, "invalid_argument"),
    (
        r#"storage(Object.assign(() => 0, {op: "keys"}))"#,
        "invalid_argument",
    ),
    (
        r#"storage(new Proxy({op: "keys"}, {}))"#,
        "invalid_argument",
    ),
    // Exact own keys, symbols and non-enumerable keys included.
    ("storage({})", "invalid_argument"),
    (r#"storage({op: "keys", extra: 1})"#, "invalid_argument"),
    (r#"storage({op: "keys", keys: []})"#, "invalid_argument"),
    (r#"storage({op: "get"})"#, "invalid_argument"),
    (r#"storage({op: "set", keys: ["a"]})"#, "invalid_argument"),
    (
        r#"storage({op: "remove", keys: ["a"], values: ["b"]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "keys", [Symbol()]: 1})"#,
        "invalid_argument",
    ),
    (
        r#"storage(Object.defineProperty({op: "keys"}, "hidden", {value: 1}))"#,
        "invalid_argument",
    ),
    (
        r#"storage(Object.create({op: "keys"}))"#,
        "invalid_argument",
    ),
    // The op.
    (r#"storage({op: "nope"})"#, "invalid_argument"),
    (r#"storage({op: "persistent!"})"#, "invalid_argument"),
    (r#"storage({op: "keys".repeat(1000)})"#, "invalid_argument"),
    ("storage({op: 1})", "invalid_argument"),
    (r#"storage({op: new String("keys")})"#, "invalid_argument"),
    (
        r#"storage({get op() { throw new Error("getter"); }})"#,
        "invalid_argument",
    ),
    // The arrays: genuine, with Array.prototype, never a proxy, with no holes.
    (r#"storage({op: "get", keys: "k"})"#, "invalid_argument"),
    (
        r#"storage({op: "get", keys: {length: 1, 0: "k"}})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "get", keys: new Proxy(["k"], {})})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "get", keys: Object.setPrototypeOf(["k"], null)})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "get", keys: (class extends Array {}).from(["k"])})"#,
        "invalid_argument",
    ),
    (r#"storage({op: "get", keys: [, "k"]})"#, "invalid_argument"),
    (
        r#"storage({op: "get", keys: ["k", , "k"]})"#,
        "invalid_argument",
    ),
    // A list longer than a store can hold, before any element is read.
    (
        r#"(() => { const keys = []; keys.length = 2 ** 32 - 1; return storage({op: "get", keys}); })()"#,
        "too_large",
    ),
    (
        r#"(() => { const keys = ["k"]; keys.length = 2 ** 32 - 1; return storage({op: "remove", keys}); })()"#,
        "too_large",
    ),
    // The strings.
    (r#"storage({op: "get", keys: [1]})"#, "invalid_argument"),
    (
        r#"storage({op: "get", keys: [new String("k")]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "set", keys: ["k"], values: [null]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "set", keys: ["k"], values: [undefined]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "set", keys: ["k", "j"], values: ["v"]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "set", keys: ["k"], values: ["v", "w"]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "set", keys: ["\ud800"], values: ["v"]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "set", keys: ["k"], values: ["x\udc00"]})"#,
        "invalid_argument",
    ),
    (
        r#"storage({op: "get", keys: ["k", "\udbff"]})"#,
        "invalid_argument",
    ),
    // A key over 1 KiB: by its UTF-16 length, or by its UTF-8 bytes once converted.
    (
        r#"storage({op: "get", keys: ["x".repeat(1025)]})"#,
        "too_large",
    ),
    (
        r#"storage({op: "remove", keys: ["\u00e9".repeat(513)]})"#,
        "too_large",
    ),
    (
        r#"storage({op: "set", keys: ["k", "x".repeat(1025)], values: ["w", "v"]})"#,
        "too_large",
    ),
    // A getter that shrinks the array leaves `undefined` where an element was.
    (
        r#"(() => { const keys = ["a", "b"]; Object.defineProperty(keys, 0, {get() { keys.length = 0; return "a"; }}); return storage({op: "remove", keys}); })()"#,
        "invalid_argument",
    ),
    (
        r#"(() => { const values = ["a", "b"]; const keys = Object.defineProperty(["", "j"], 0, {get() { values.length = 1; return "k"; }}); return storage({op: "set", keys, values}); })()"#,
        "invalid_argument",
    ),
];

#[test]
fn hostile_requests_are_refused_and_change_nothing() -> TestResult {
    let storage = Storage::persistent(map(&[("k", "v")]));
    let mut source = String::from("const results = [];\n");
    for (expression, _) in HOSTILE {
        writeln!(
            source,
            "try {{ results.push(String({expression})); }} catch (error) {{ results.push('code:' + error.code); }}"
        )?;
    }
    source.push_str("for (const result of results) console.log(result);\nlog(code({op: 'keys'}));");
    let lines = lines_over(&source, &storage)?;
    assert_eq!(lines.len(), HOSTILE.len() + 1, "{lines:?}");
    for ((expression, expected), line) in HOSTILE.iter().zip(&lines) {
        assert_eq!(line, &format!("code:{expected}"), "{expression}");
    }
    // The session still takes calls, and nothing reached the store.
    assert_eq!(lines.last().map(String::as_str), Some(r#"["k"]"#));
    assert_eq!(contents(&storage), [("k".into(), "v".into())]);
    assert!(storage.take().is_empty());
    Ok(())
}

/// A proxy on `Array.prototype`'s chain that answers every index with `""` and counts the
/// reads, and `sparse(length)`, an array of holes.
const ANSWERING_PROXY: &str = r#"
    let traps = 0;
    Object.setPrototypeOf(Array.prototype, new Proxy(Object.prototype, {
      get(target, key, receiver) {
        if (typeof key === "string" && /^[0-9]+$/.test(key)) { traps++; return ""; }
        return Reflect.get(target, key, receiver);
      },
    }));
    const sparse = (length) => { const list = []; list.length = length; return list; };
"#;

/// `[[Get]]` on a hole walks the prototype chain, and a bundle can put a proxy there that
/// answers every index with `""`, which charges nothing against the call's bytes. So a
/// list's length is held to the most keys a store holds before any element is read.
#[test]
fn a_list_longer_than_a_store_can_hold_is_refused_before_any_element_is_read() -> TestResult {
    let storage = Storage::persistent(Map::new());
    let lines = lines_over(
        &format!(
            r#"{ANSWERING_PROXY}
            const results = [];
            results.push(code({{op: "remove", keys: sparse({over})}}), traps);
            results.push(code({{op: "get", keys: sparse({over})}}), traps);
            results.push(code({{op: "set", keys: [""], values: sparse({over})}}), traps);
            // At the limit, every hole is read once, through the proxy.
            results.push(code({{op: "remove", keys: sparse({MAX_ENTRIES})}}), traps);
            results.push(code({{op: "get", keys: sparse(2)}}), traps);
            Object.setPrototypeOf(Array.prototype, Object.prototype);
            log(results);
            "#,
            over = MAX_ENTRIES + 1,
        ),
        &storage,
    )?;
    assert_eq!(
        lines,
        [format!(
            r#"["code:too_large",0,"code:too_large",0,"code:too_large",0,null,{MAX_ENTRIES},[null,null],{}]"#,
            MAX_ENTRIES + 2
        )]
    );
    Ok(())
}

/// Without the bound this call reads about 4 billion elements through the proxy, growing a
/// Rust vector outside the engine's heap limit.
#[test]
fn a_sparse_list_of_the_longest_length_is_refused_at_once() -> TestResult {
    let storage = Storage::persistent(Map::new());
    let lines = lines_over(
        &format!(
            r#"{ANSWERING_PROXY}
            const result = code({{op: "get", keys: sparse(2 ** 32 - 1)}});
            Object.setPrototypeOf(Array.prototype, Object.prototype);
            log([result, traps]);
            "#
        ),
        &storage,
    )?;
    assert_eq!(lines, [r#"["code:too_large",0]"#]);
    Ok(())
}

#[test]
fn a_key_of_exactly_one_kib_is_taken() -> TestResult {
    let storage = Storage::persistent(Map::new());
    let lines = lines_over(
        r#"
        log(code({op: "set", keys: ["x".repeat(1024), "\u00e9".repeat(512)], values: ["1", "2"]}));
        log(code({op: "get", keys: ["x".repeat(1024)]}));
        "#,
        &storage,
    )?;
    assert_eq!(lines, [r#""undefined""#, r#"["1"]"#]);
    Ok(())
}

#[test]
fn a_storage_call_from_a_getter_is_reentrant() -> TestResult {
    let storage = Storage::persistent(map(&[("k", "v")]));
    let lines = lines_over(
        r#"
        const inner = [];
        const request = {
          get op() { inner.push(code({op: "keys"})); return "set"; },
          keys: Object.defineProperty([], 0, {
            get() { inner.push(code({op: "clear"})); return "k"; }, enumerable: true,
          }),
          values: ["new"],
        };
        log(code(request));
        log(inner);
        // A getter of the acknowledgement runs while it is decoded, too.
        __dekto.acknowledge({get version() {
          inner.push(code({op: "get", keys: ["k"]}));
          return __dekto.startup.version;
        }});
        log(inner);
        log(code({op: "get", keys: ["k"]}));
        "#,
        &storage,
    )?;
    assert_eq!(
        lines,
        [
            r#""undefined""#,
            r#"["code:reentrant","code:reentrant"]"#,
            r#"["code:reentrant","code:reentrant","code:reentrant"]"#,
            r#"["new"]"#,
        ]
    );
    Ok(())
}

#[test]
fn the_call_budget_is_shared_and_stops_reading_at_the_first_string_past_it() -> TestResult {
    let storage = Storage::persistent(Map::new());
    let lines = lines_over(
        &format!(
            r#"
            let reads = 0;
            const counted = Object.defineProperty(["", ""], 1, {{
              get() {{ reads++; return "v"; }}, enumerable: true,
            }});
            // A value of exactly the call's limit fits alone (the store, not the call,
            // refuses it); after two key bytes it does not, and the next value is not read.
            counted[0] = "x".repeat({MAX_CALL_BYTES});
            log(code({{op: "set", keys: ["a", "b"], values: counted}}));
            log(reads);
            log(code({{op: "set", keys: [""], values: [counted[0]]}}));
            log(code({{op: "keys"}}));
            "#
        ),
        &storage,
    )?;
    assert_eq!(
        lines,
        [r#""code:too_large""#, "0", r#""code:storage_full""#, "[]"]
    );
    Ok(())
}

/// A wide string fits the heap, but its UTF-8 copy (three bytes per code unit, against two
/// in the engine) would not: refusing it by its UTF-16 length is what keeps the session.
#[test]
fn an_oversized_string_is_refused_before_it_is_converted() -> TestResult {
    const HEAP: usize = 32 * 1024 * 1024;
    // After 6 MiB of keys (6,144 of 1 KiB, each converted alone), 3 Mi wide units (6 MiB in
    // the engine, a 9 MiB copy) are past what is left of the call, though within its limit
    // alone. They are built before the heap is measured, and what is left cannot hold the
    // copy.
    let count = 6 * 1024;
    let three = 3 * 1024 * 1024;
    let storage = Storage::persistent(Map::new());
    let edge = run_with_headroom(
        &format!(
            r#"
            const keys = Array.from({{length: {count}}}, (_, index) => String(index).padStart(1024, "k"));
            const values = Array({count}).fill("");
            values[0] = "\u0800".repeat({three});
            "#
        ),
        r#"return [code({op: "set", keys, values}), code({op: "keys"})];"#,
        &storage,
    )?;
    assert_eq!(edge.returned, Ok(json!(["code:too_large", []])));
    assert_eq!(edge.reason, StopReason::Shutdown);
    assert!(storage.take().is_empty());

    // The cases below stay on a fixed heap: each holds one or two large blocks, and none
    // failed in 300 runs, 200 of them beside a thread churning large blocks.
    let units = MAX_CALL_BYTES + 1;
    // Alone: 16 MiB in the engine, a 24 MiB copy.
    let alone = format!(
        r#"
        const wide = "\u0800".repeat({units});
        log(code({{op: "set", keys: ["k"], values: [wide]}}));
        log("alive");
        "#
    );
    // A key: 3 Mi wide units are within the call's limit but past a key's; held with
    // 18 MiB more, its 9 MiB copy would not fit.
    let nine = 9 * 1024 * 1024;
    let key = format!(
        r#"
        const key = "\u0800".repeat({three});
        const filler = "\u0800".repeat({nine});
        log(code({{op: "get", keys: [key]}}));
        log("alive");
        "#
    );
    for source in [alone, key] {
        let storage = Storage::persistent(Map::new());
        let (lines, reason) = run_over(&source, &storage, HEAP)?;
        assert_eq!(lines, [r#""code:too_large""#, r#""alive""#]);
        assert_eq!(reason, StopReason::Shutdown);
        assert!(storage.take().is_empty());
    }
    Ok(())
}

#[test]
fn a_full_store_refuses_the_whole_call_and_stays_as_it_was() -> TestResult {
    // At the entry cap: one more key is refused, replacing a value is not.
    let entries: Map = (0..MAX_ENTRIES)
        .map(|index| (format!("{index:05}").into(), Box::<str>::from("")))
        .collect();
    let storage = Storage::persistent(entries.clone());
    let lines = lines_over(
        r#"
        log(code({op: "set", keys: ["00000", "new"], values: ["changed", ""]}));
        log(code({op: "get", keys: ["00000"]}));
        log(code({op: "set", keys: ["00000"], values: ["changed"]}));
        "#,
        &storage,
    )?;
    assert_eq!(
        lines,
        [r#""code:storage_full""#, r#"[""]"#, r#""undefined""#]
    );
    // At the byte cap: one big value fills the store.
    let big = "x".repeat(MAX_STORE_BYTES - dekto_storage::ENTRY_OVERHEAD_BYTES - "big".len());
    let storage = Storage::persistent(map(&[("big", &big)]));
    let lines = lines_over(
        r#"
        log(code({op: "set", keys: ["a"], values: [""]}));
        // Reading the value twice would copy past the call's limit.
        log(code({op: "get", keys: ["big", "big"]}));
        log(code({op: "keys"}));
        "#,
        &storage,
    )?;
    assert_eq!(
        lines,
        [
            r#""code:storage_full""#,
            r#""code:too_large""#,
            r#"["big"]"#
        ]
    );
    assert_eq!(contents(&storage), [("big".into(), big)]);
    assert!(storage.take().is_empty());
    Ok(())
}

#[test]
fn a_stopped_session_is_refused() -> TestResult {
    let storage = Storage::persistent(map(&[("k", "v")]));
    let (lines, reason) = run_over(
        &format!(
            r#"
            {ACK}
            try {{ __dekto.commit({{version: 0, ops: 7}}); }} catch (_) {{}}
            log(code({{op: "set", keys: ["k"], values: ["changed"]}}));
            log(code({{op: "get", keys: ["k"]}}));
            log(code({{op: "persistent"}}));
            "#
        ),
        &storage,
        Limits::default().memory_bytes,
    )?;
    assert!(matches!(reason, StopReason::Decode { .. }), "{reason:?}");
    assert_eq!(
        lines,
        [
            r#""code:stopped""#,
            r#""code:stopped""#,
            r#""code:stopped""#
        ]
    );
    assert_eq!(contents(&storage), [("k".into(), "v".into())]);
    assert!(storage.take().is_empty());
    Ok(())
}

#[test]
fn an_interrupted_session_is_refused() {
    let storage = Storage::persistent(map(&[("k", "v")]));
    let mut options = options(&format!(
        r#"{PRELUDE}{CODE}
        setTimeout(() => {{
          console.log("hold");
          log(code({{op: "set", keys: ["k"], values: ["changed"]}}));
        }});
        "#
    ));
    options.storage = storage.clone();
    let (running, release) = Running::holding(
        options,
        |output| matches!(output, Output::Console { text, .. } if text == "hold"),
    );
    let mut lines = running.evaluated;
    loop {
        if let Output::Console { text, .. } = running.outputs.recv().unwrap() {
            lines.push(text);
            break;
        }
    }
    // Raised while JS is held inside `console.log`, as a session replacement raises it.
    running.handle.shutdown();
    drop(release);
    loop {
        match running.outputs.recv().unwrap() {
            Output::Console { text, .. } => lines.push(text),
            Output::Stopped(_) => break,
            _ => {}
        }
    }
    running.handle.join().unwrap();
    assert_eq!(lines, ["hold", r#""code:stopped""#]);
    assert_eq!(contents(&storage), [("k".into(), "v".into())]);
}

#[test]
fn running_out_of_memory_while_building_a_result_stops_the_session() -> TestResult {
    const HEAP: usize = 6 * 1024 * 1024;
    // Seven 1 MiB values, written by native: JS never held them, and copying them into the
    // engine passes its heap.
    let value = "x".repeat(1024 * 1024);
    let names: Vec<String> = (0..7).map(|index| format!("value{index}")).collect();
    let entries: Vec<(&str, &str)> = names
        .iter()
        .map(|name| (name.as_str(), value.as_str()))
        .collect();
    let storage = Storage::persistent(map(&entries));
    let (lines, reason) = run_over(
        &format!(
            r#"
            try {{
              storage({{op: "get", keys: {names:?}}});
              console.log("returned");
            }} catch (_) {{
              console.log("caught");
            }}
            console.log("after");
            "#
        ),
        &storage,
        HEAP,
    )?;
    assert_eq!(lines, Vec::<String>::new());
    assert_eq!(reason, StopReason::OutOfMemory { limit_bytes: HEAP });
    assert_eq!(contents(&storage).len(), 7);
    Ok(())
}

/// The whole run: once the session stops, the bundle logs nothing more. Its filler can also
/// exhaust the heap before the call, because the allocator may charge a block more than it
/// asked for; [`a_conversion_the_heap_cannot_hold_stops_the_session`] reaches the call
/// every time.
#[test]
fn running_out_of_memory_while_converting_a_string_stops_the_session() -> TestResult {
    const HEAP: usize = 32 * 1024 * 1024;
    // 4 Mi wide units are within the call's limit, so they are converted; with 14 MiB more
    // held, the 12 MiB copy does not fit. The engine's failure is not a refusal.
    let four = 4 * 1024 * 1024;
    let seven = 7 * 1024 * 1024;
    let storage = Storage::persistent(Map::new());
    let (lines, reason) = run_over(
        &format!(
            r#"
            const filler = "\u0800".repeat({seven});
            const wide = "\u0800".repeat({four});
            try {{
              storage({{op: "set", keys: ["k"], values: [wide]}});
              console.log("returned");
            }} catch (error) {{
              console.log("caught", error.code);
            }}
            console.log("after");
            "#
        ),
        &storage,
        HEAP,
    )?;
    assert_eq!(lines, Vec::<String>::new());
    assert_eq!(reason, StopReason::OutOfMemory { limit_bytes: HEAP });
    assert!(storage.take().is_empty());
    Ok(())
}

/// 4 Mi wide units are within the call's limit, so they are converted, and their 12 MiB
/// copy is the call's first large request. They are built before the heap is measured, and
/// what is left cannot hold the copy: the engine's failure stops the session rather than
/// becoming a refusal.
#[test]
fn a_conversion_the_heap_cannot_hold_stops_the_session() -> TestResult {
    let four = 4 * 1024 * 1024;
    let storage = Storage::persistent(Map::new());
    let edge = run_with_headroom(
        &format!(r#"const wide = "\u0800".repeat({four});"#),
        r#"return storage({op: "set", keys: ["k"], values: [wide]});"#,
        &storage,
    )?;
    assert_eq!(edge.returned, Err("out of memory".to_owned()));
    assert_eq!(
        edge.reason,
        StopReason::OutOfMemory {
            limit_bytes: Limits::default().memory_bytes
        }
    );
    assert!(storage.take().is_empty());
    Ok(())
}

#[test]
fn the_facade_works_end_to_end_through_the_member() -> TestResult {
    let source = bundle_app(
        br#"
        import {AsyncStorage, Storage, useAsyncStorage} from './src/index.ts';
        const log = (value) => console.log(JSON.stringify(value));
        log(Storage.persistent);
        log(Storage.getItem("seeded"));
        Storage.setItem("a", "1");
        log([Storage.getItem("a"), Storage.getItem("missing")]);
        const item = useAsyncStorage("hooked");
        AsyncStorage.multiSet([["b", "2"], ["c", "3"]])
          .then(() => item.setItem("h"))
          .then(() => AsyncStorage.multiGet(["a", "b", "x"]))
          .then(log)
          .then(() => AsyncStorage.getAllKeys())
          .then(log)
          .then(() => AsyncStorage.multiRemove(["a", "seeded"]))
          .then(() => AsyncStorage.setItem("\ud800", "v"))
          .catch((error) => log(error.code))
          .then(() => {
            try { Storage.setItem("k".repeat(1025), "v"); } catch (error) { log(error.code); }
          })
          .then(() => log(Storage.getAllKeys()));
        "#,
    )?;
    let storage = Storage::persistent(map(&[("seeded", "yes")]));
    let mut options = options(&source);
    options.storage = storage.clone();
    let (outputs, reason) = manual_options(options, Vec::new())?;
    assert_eq!(reason, StopReason::Shutdown);
    assert_eq!(
        logged(&outputs),
        [
            "true",
            r#""yes""#,
            r#"["1",null]"#,
            r#"[["a","1"],["b","2"],["x",null]]"#,
            r#"["a","b","c","hooked","seeded"]"#,
            r#""invalid_argument""#,
            r#""too_large""#,
            r#"["b","c","hooked"]"#,
        ]
    );
    assert_eq!(
        contents(&storage),
        [
            ("b".into(), "2".into()),
            ("c".into(), "3".into()),
            ("hooked".into(), "h".into()),
        ]
    );
    Ok(())
}

#[test]
fn json_stringify_escapes_a_lone_surrogate_on_the_pinned_engine() -> TestResult {
    // Apps store JSON text, so a value built with `JSON.stringify` is well formed even
    // when the data it encodes holds a lone surrogate.
    let storage = Options::memory_storage();
    let lines = lines_over(
        r#"
        const text = JSON.stringify({text: "\ud800"});
        log(code({op: "set", keys: ["k"], values: [text]}));
        log(JSON.parse(storage({op: "get", keys: ["k"]})[0]).text === "\ud800");
        "#,
        &storage,
    )?;
    assert_eq!(lines, [r#""undefined""#, "true"]);
    Ok(())
}

#[test]
fn a_memory_store_keeps_its_values_across_sessions() -> TestResult {
    let storage = Options::memory_storage();
    lines_over(
        r#"storage({op: "set", keys: ["k"], values: ["v"]});"#,
        &storage,
    )?;
    let lines = lines_over(r#"log(storage({op: "get", keys: ["k"]}));"#, &storage)?;
    assert_eq!(lines, [r#"["v"]"#]);
    assert!(storage.take().is_empty());
    Ok(())
}
