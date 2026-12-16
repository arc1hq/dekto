//! `ReadableStream`, its reader and its controller as `web/streams.js` defines them, and
//! the loader that runs that file on their first use, run as whole bundles on the virtual
//! clock. The expected values are the Streams standard's.

use super::web_globals::{GET, global, logged, shapes, tag};
use super::*;
use serde_json::{Value as Json, json};

/// `kinds()` lists how each of the three globals is defined now, reading none of them, and
/// `kinds(names)` does for others.
pub(super) const KINDS: &str = r"
    const NAMES = ['ReadableStream', 'ReadableStreamDefaultReader', 'ReadableStreamDefaultController'];
    const kinds = (names = NAMES) => names.map((name) => {
        const property = Object.getOwnPropertyDescriptor(globalThis, name);
        return property === undefined ? 'absent' : 'value' in property ? 'data' : 'accessor';
    });
";

/// What a controller's `enqueue` and `close` throw once the stream takes nothing more.
pub(super) const REFUSED: &str = "TypeError: The stream is closed, closing or errored";

/// Runs the async function body `body` after [`KINDS`] and these helpers, and returns what
/// it logged:
///
/// - `source(hooks, strategy)` is `[stream, controller]` for `new ReadableStream`;
/// - `collect(stream)` resolves to the chunks `for await` reads;
/// - `outcome(promise)` resolves to what it settled with, an error as `"<name>: <message>"`;
/// - `turns()` resolves once every queued microtask has run.
pub(super) fn streamed(body: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    logged(&format!(
        r"{KINDS}
        const source = (hooks, strategy) => {{
            let controller;
            const stream = new ReadableStream(
                {{ start(given) {{ controller = given; }}, ...hooks }}, strategy);
            return [stream, controller];
        }};
        const collect = async (stream) => {{
            const chunks = [];
            for await (const chunk of stream) chunks.push(chunk);
            return chunks;
        }};
        const outcome = (promise) => promise.then(
            (value) => value === undefined ? 'fulfilled' : value,
            (error) => error instanceof Error ? `${{error.name}}: ${{error.message}}` : ['rejected', error]);
        const turns = () => new Promise((resolve) => setTimeout(resolve));
        (async () => {{ {body} }})().catch((error) => log(['failed', String(error), error.stack]));"
    ))
}

#[test]
fn the_stream_globals_have_the_standard_shape() -> TestResult {
    let (get, global) = (GET, global());
    // The comma expression reads one first, which loads the file.
    let shapes = shapes(
        "(ReadableStream, ['ReadableStream', 'ReadableStreamDefaultReader',
            'ReadableStreamDefaultController'])",
    )?;
    assert_eq!(
        shapes,
        json!({
            "ReadableStream": {
                "property": global, "name": "ReadableStream", "length": 0,
                "tag": tag("ReadableStream"),
                "members": {
                    "locked": get, "cancel": 0, "getReader": 0, "pipeThrough": 1, "pipeTo": 1,
                    "tee": 0, "values": 0,
                },
                "statics": {"from": 1}, "enumerable": [],
            },
            "ReadableStreamDefaultReader": {
                "property": global, "name": "ReadableStreamDefaultReader", "length": 1,
                "tag": tag("ReadableStreamDefaultReader"),
                "members": {"closed": get, "cancel": 0, "read": 0, "releaseLock": 0},
                "statics": {}, "enumerable": [],
            },
            "ReadableStreamDefaultController": {
                "property": global, "name": "ReadableStreamDefaultController", "length": 0,
                "tag": tag("ReadableStreamDefaultController"),
                "members": {"desiredSize": get, "close": 0, "enqueue": 0, "error": 0},
                "statics": {}, "enumerable": [],
            },
        })
    );
    Ok(())
}

#[test]
fn reading_one_stream_global_replaces_all_three_by_plain_properties() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}
        const before = Object.getOwnPropertyDescriptor(globalThis, 'ReadableStream');
        log([before.enumerable, before.configurable, 'ReadableStream' in globalThis,
            Object.keys(globalThis).includes('ReadableStream'), kinds()]);
        const type = ReadableStreamDefaultReader;
        log([kinds(), type.name, type === ReadableStreamDefaultReader,
            before.get() === ReadableStream, before.get.call({{}}) === ReadableStream]);"
    ))?;
    assert_eq!(
        logged,
        [
            json!([
                false,
                true,
                true,
                false,
                ["accessor", "accessor", "accessor"]
            ]),
            json!([
                ["data", "data", "data"],
                "ReadableStreamDefaultReader",
                true,
                true,
                true
            ]),
        ]
    );
    Ok(())
}

#[test]
fn what_a_bundle_puts_in_place_of_a_stream_global_wins_and_loads_nothing() -> TestResult {
    // A classic script's own `function` and `var` take the global's place too.
    for replace in [
        "globalThis.ReadableStream = Mock;",
        "ReadableStream = Mock;",
        "Object.defineProperty(globalThis, 'ReadableStream',
            { value: Mock, writable: true, configurable: true });",
        "var ReadableStream = Mock;",
        "function ReadableStream() {} ReadableStream.mock = true;",
    ] {
        let logged = logged(&format!(
            r"{KINDS}
            function Mock() {{}}
            Mock.mock = true;
            {replace}
            log([ReadableStream.mock, kinds()]);
            delete globalThis.ReadableStreamDefaultController;
            log([ReadableStreamDefaultReader.name, ReadableStream.mock, kinds()]);
            ReadableStream = 1;
            log([ReadableStream]);"
        ))?;
        assert_eq!(
            logged,
            [
                json!([true, ["data", "accessor", "accessor"]]),
                // Loading for another global brings back neither a mock nor a deleted one.
                json!([
                    "ReadableStreamDefaultReader",
                    true,
                    ["data", "data", "absent"]
                ]),
                json!([1]),
            ],
            "{replace}"
        );
    }
    Ok(())
}

#[test]
fn assigning_through_an_object_that_inherits_the_globals_leaves_them_alone() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}
        const sandbox = Object.create(globalThis);
        sandbox.ReadableStream = 'own';
        log([Object.getOwnPropertyDescriptor(sandbox, 'ReadableStream'), kinds()]);
        delete sandbox.ReadableStream;
        log([sandbox.ReadableStream === ReadableStream, Object.keys(sandbox), kinds()]);"
    ))?;
    assert_eq!(
        logged,
        [
            json!([
                {"value": "own", "writable": true, "enumerable": true, "configurable": true},
                ["accessor", "accessor", "accessor"]
            ]),
            json!([true, [], ["data", "data", "data"]]),
        ]
    );
    Ok(())
}

#[test]
fn a_frozen_global_object_still_gives_the_stream_globals() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}
        Object.freeze(globalThis);
        log([ReadableStream.name, ReadableStream === ReadableStream,
            new ReadableStream().getReader() instanceof ReadableStreamDefaultReader, kinds()]);"
    ))?;
    assert_eq!(
        logged,
        [json!([
            "ReadableStream",
            true,
            true,
            ["accessor", "accessor", "accessor"]
        ])]
    );
    Ok(())
}

#[test]
fn a_load_that_runs_out_of_stack_throws_and_the_next_read_tries_again() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}
        let failed = 0, intact = true, loaded, native = false;
        // A stack trace's call sites expose the functions on the stack: the native loader,
        // which is on it while a file loads, must not be among them.
        Error.prepareStackTrace = (error, sites) => {{
            for (const site of sites) native ||= site.isNative();
            return '';
        }};
        // Reads the global where the stack has run out, then once in each frame on the way
        // back until a load has room.
        const dive = () => {{
            try {{ dive(); }} catch (_) {{}}
            if (loaded !== undefined) return;
            try {{ ReadableStream; loaded = kinds(); }}
            catch (_) {{ failed++; intact &&= kinds().every((kind) => kind === 'accessor'); }}
        }};
        dive();
        Error.prepareStackTrace = undefined;
        log([failed > 0, intact, loaded, new ReadableStream().locked, native]);"
    ))?;
    assert_eq!(
        logged,
        [json!([true, true, ["data", "data", "data"], false, false])]
    );
    Ok(())
}

/// The engine's own count of the heap a session keeps once the bundle `source` has nothing
/// left to do.
pub(super) fn heap_after(source: &str) -> i64 {
    let running = Running::start(options(source));
    let usage = running.handle.collected_heap().unwrap();
    let used = usage.recv_timeout(DEADLINE).unwrap().memory_used_size;
    running.stop();
    used
}

#[test]
fn a_session_that_uses_no_stream_pays_only_for_the_accessors() {
    // Deleting the twenty-one accessors lets go of them. The loader stays: a response's body
    // may still need the files.
    let without = heap_after(
        "for (const name of ['ReadableStream', 'ReadableStreamDefaultReader',
            'ReadableStreamDefaultController', 'WritableStream', 'WritableStreamDefaultWriter',
            'WritableStreamDefaultController', 'TransformStream',
            'TransformStreamDefaultController', 'TextEncoderStream', 'TextDecoderStream',
            'CountQueuingStrategy', 'ByteLengthQueuingStrategy', 'crypto', 'Crypto',
            'structuredClone', 'Blob', 'File', 'FormData', 'WebSocket', 'MessageEvent',
            'CloseEvent'])
            delete globalThis[name];",
    );
    let unused = heap_after("");
    let readable = heap_after("ReadableStream;");
    let all = heap_after("TransformStream;");
    // About 520 bytes for each accessor, and 1,500 for the native functions of a socket, which
    // nothing but its accessors holds.
    assert!(
        (1..14_500).contains(&(unused - without)),
        "{without} -> {unused}"
    );
    assert!(readable - unused > 20_000, "{unused} -> {readable}");
    // The readable side loads without the rest.
    assert!(all - readable > 20_000, "{readable} -> {all}");
}

#[test]
fn chunks_are_read_in_order_and_the_source_is_pulled_to_the_mark() -> TestResult {
    let logged = streamed(
        r"
        const events = [];
        let count = 0;
        const [stream, controller] = source({
            pull(given) {
                events.push(`pull ${given === controller} ${given.desiredSize}`);
                given.enqueue(++count);
                if (count === 5) given.close();
            },
        }, { highWaterMark: 2 });
        events.push(controller.desiredSize);
        await turns();
        events.push(controller.desiredSize);
        const reader = stream.getReader();
        const reads = [reader.read(), reader.read(), reader.read()];
        for (const read of reads) events.push((await read).value);
        await turns();
        events.push(await reader.read(), await reader.read(), await reader.read(),
            controller.desiredSize, await outcome(reader.closed));
        log(events);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            2, "pull true 2", "pull true 1", 0, "pull true 1", "pull true 2", 1, "pull true 1", 2,
            3, {"value": 4, "done": false}, {"value": 5, "done": false}, {"done": true}, 0,
            "fulfilled"
        ])]
    );
    Ok(())
}

#[test]
fn a_size_function_sets_the_queue_total_and_a_bad_size_errors_the_stream() -> TestResult {
    let logged = streamed(
        r"
        let context = 'unset';
        const [, controller] = source({}, { highWaterMark: '10',
            size: function (chunk) { 'use strict'; context = this; return chunk.length; } });
        controller.enqueue('four');
        controller.enqueue('');
        log([controller.desiredSize, context === undefined]);
        for (const size of [() => NaN, () => -1, () => Infinity, () => { throw new Error('size'); },
            () => Symbol()]) {
            const [stream, controller] = source({}, { size });
            log([thrown(() => controller.enqueue('a')).split(':')[0], controller.desiredSize,
                thrown(() => controller.enqueue('b')),
                (await outcome(stream.getReader().read())).split(':')[0]]);
        }
        // Taking these off their own sum in order ends just below 0.
        const [stream, floating] = source({}, { highWaterMark: 0, size: (chunk) => chunk });
        const reader = stream.getReader(), sizes = [0.1, 0.4, 0.1];
        for (const size of sizes) floating.enqueue(size);
        for (const _ of sizes) await reader.read();
        log(floating.desiredSize);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([6, true]),
            json!(["RangeError", null, REFUSED, "RangeError"]),
            json!(["RangeError", null, REFUSED, "RangeError"]),
            json!(["RangeError", null, REFUSED, "RangeError"]),
            json!(["Error", null, REFUSED, "Error"]),
            json!(["TypeError", null, REFUSED, "TypeError"]),
            json!(0),
        ]
    );
    Ok(())
}

#[test]
fn constructor_arguments_are_checked_as_the_standard_orders_them() -> TestResult {
    let logged = streamed(
        r"
        const order = [];
        const spy = (names) => Object.defineProperties({}, Object.fromEntries(names.map((name) =>
            [name, { get() { order.push(name); } }])));
        new ReadableStream(spy(['type', 'start', 'pull', 'cancel']), spy(['size', 'highWaterMark']));
        log(order);
        const type = (value) => () => new ReadableStream({ type: value });
        log([() => new ReadableStream(null), () => new ReadableStream(1), type('bytes'), type('owning'),
            () => new ReadableStream({ start: 1 }), () => new ReadableStream({ pull: null }),
            () => new ReadableStream({ cancel: {} }), () => new ReadableStream({}, 1),
            () => new ReadableStream({}, { size: 1 }), () => new ReadableStream({}, { highWaterMark: -1 }),
            () => new ReadableStream({}, { highWaterMark: 'x' }), () => ReadableStream(),
            () => new ReadableStream({ start() { throw new Error('start'); } }),
            () => new ReadableStreamDefaultController(), () => new ReadableStreamDefaultReader(),
            () => new ReadableStreamDefaultReader({}), () => new ReadableStream().getReader({ mode: 'byob' }),
            () => new ReadableStream().getReader(1), () => new ReadableStream().values(1),
            () => { const stream = new ReadableStream(); stream.getReader(); stream.getReader(); },
        ].map((step) => thrown(step).split(':')[0]));
        // The names of the refused kinds are converted to strings, once.
        const name = { toString() { throw new RangeError('name'); } };
        log([type(name), () => new ReadableStream().getReader({ mode: name })].map(thrown));
        const getter = (type, key) => Object.getOwnPropertyDescriptor(type.prototype, key).get;
        const Iterator = Object.getPrototypeOf(new ReadableStream().values());
        log([thrown(() => getter(ReadableStream, 'locked').call({})).split(':')[0],
            thrown(() => ReadableStream.prototype.tee.call({})).split(':')[0],
            thrown(() => getter(ReadableStreamDefaultController, 'desiredSize').call({})).split(':')[0]]);
        // What returns a promise never throws.
        for (const call of [() => ReadableStream.prototype.cancel.call({}),
            () => getter(ReadableStreamDefaultReader, 'closed').call({}),
            () => ReadableStreamDefaultReader.prototype.read.call({}),
            () => ReadableStreamDefaultReader.prototype.cancel.call({}),
            () => Iterator.next.call({}), () => Iterator.return.call({})])
            order.push((await outcome(call())).split(':')[0]);
        log(order.slice(6));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["highWaterMark", "size", "cancel", "pull", "start", "type"]),
            json!([
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "RangeError",
                "RangeError",
                "TypeError",
                "Error",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError"
            ]),
            json!(["RangeError: name", "RangeError: name"]),
            json!(["TypeError", "TypeError", "TypeError"]),
            json!([
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError"
            ]),
        ]
    );
    Ok(())
}

#[test]
fn closing_and_erroring_reach_queued_and_waiting_reads() -> TestResult {
    let logged = streamed(
        r"
        const [closing, first] = source();
        first.enqueue('queued');
        first.close();
        const reader = closing.getReader();
        log([first.desiredSize, thrown(() => first.close()), thrown(() => first.enqueue(1)),
            await reader.read(), first.desiredSize, await reader.read(), await outcome(reader.closed)]);

        const [erring, second] = source();
        second.enqueue('lost');
        second.error('reason');
        second.error('ignored');
        const late = erring.getReader();
        log([second.desiredSize, await outcome(late.read()), await outcome(late.closed),
            await outcome(erring.cancel()), await outcome(late.cancel())]);

        const waiting = source();
        const pending = waiting[0].getReader();
        const reads = [pending.read(), pending.read()];
        waiting[1].enqueue('one');
        waiting[1].close();
        log([await reads[0], await reads[1]]);

        for (const hooks of [{ start() { return Promise.reject('start'); } },
            { pull() { throw 'pull'; } }, { async pull() { throw 'async pull'; } }])
            log([await outcome(new ReadableStream(hooks).getReader().read())]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([0, REFUSED, REFUSED, {"value": "queued", "done": false}, 0, {"done": true},
                "fulfilled"]),
            json!([
                null,
                ["rejected", "reason"],
                ["rejected", "reason"],
                "TypeError: The stream is locked to a reader",
                ["rejected", "reason"]
            ]),
            json!([{"value": "one", "done": false}, {"done": true}]),
            json!([["rejected", "start"]]),
            json!([["rejected", "pull"]]),
            json!([["rejected", "async pull"]]),
        ]
    );
    Ok(())
}

#[test]
fn cancelling_drops_the_queue_and_waits_for_the_source() -> TestResult {
    let logged = streamed(
        r"
        const events = [];
        let finish, controller;
        const hooks = {
            start(given) { controller = given; },
            cancel(reason) {
                events.push(['cancel', reason, this === hooks,
                    thrown(() => controller.enqueue(1)).split(':')[0]]);
                return new Promise((resolve) => { finish = resolve; });
            },
        };
        const stream = new ReadableStream(hooks);
        controller.enqueue('dropped');
        const reader = stream.getReader();
        log([(await outcome(stream.cancel())).split(':')[0], stream.locked]);
        const cancelling = outcome(reader.cancel('why')).then((value) => events.push(value));
        events.push(await reader.read(), await outcome(reader.closed));
        await turns();
        events.push('turns');
        finish('not passed on');
        await cancelling;
        log(events);
        const failing = (cancel) => new ReadableStream({ cancel }).cancel();
        log([await outcome(failing(() => { throw 'thrown'; })),
            await outcome(failing(async () => { throw 'rejected'; })),
            await outcome(new ReadableStream().cancel())]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["TypeError", true]),
            json!([["cancel", "why", true, "TypeError"], {"done": true}, "fulfilled", "turns",
                "fulfilled"]),
            json!([
                ["rejected", "thrown"],
                ["rejected", "rejected"],
                "fulfilled"
            ]),
        ]
    );
    Ok(())
}

#[test]
fn releasing_a_reader_rejects_its_reads_and_leaves_the_stream_usable() -> TestResult {
    let logged = streamed(
        r"
        const [stream, controller] = source();
        const first = stream.getReader(), closed = first.closed;
        const pending = [first.read(), first.read()];
        first.releaseLock();
        first.releaseLock();
        const names = [];
        for (const promise of [...pending, closed, first.closed, first.read(), first.cancel()])
            names.push((await outcome(promise)).split(':')[0]);
        log([names, closed === first.closed, stream.locked]);
        controller.enqueue('next');
        const second = new ReadableStreamDefaultReader(stream);
        log([await second.read(), stream.locked]);
        controller.close();
        const before = second.closed;
        second.releaseLock();
        log([await outcome(before), (await outcome(second.closed)).split(':')[0]]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                [
                    "TypeError",
                    "TypeError",
                    "TypeError",
                    "TypeError",
                    "TypeError",
                    "TypeError"
                ],
                true,
                false
            ]),
            json!([{"value": "next", "done": false}, true]),
            json!(["fulfilled", "TypeError"]),
        ]
    );
    Ok(())
}

#[test]
fn a_promise_the_app_never_looks_at_is_no_unhandled_rejection() -> TestResult {
    // `logged` fails on an uncaught exception, so ending without one is the assertion.
    let logged = streamed(
        r"
        const [stream, controller] = source();
        const reader = stream.getReader();
        reader.releaseLock();
        stream.getReader();
        controller.error(new Error('unseen'));
        await turns();
        log('quiet');
        ",
    )?;
    assert_eq!(logged, [json!("quiet")]);
    Ok(())
}

#[test]
fn iterating_ends_the_stream_unless_told_not_to() -> TestResult {
    let logged = streamed(
        r"
        const cancels = [];
        const numbers = () => {
            const [stream, controller] = source({ cancel(reason) { cancels.push(reason ?? 'none'); } });
            for (const chunk of [1, 2, 3]) controller.enqueue(chunk);
            return [stream, controller];
        };
        const [whole, ending] = numbers();
        ending.close();
        log([await collect(whole), whole.locked, cancels]);
        const [broken] = numbers();
        for await (const chunk of broken) if (chunk === 2) break;
        log([cancels, broken.locked, await broken.getReader().read()]);
        const [thrower] = numbers();
        try { for await (const _ of thrower) throw new Error('body'); }
        catch (error) { log([error.message, cancels, thrower.locked]); }
        const [kept] = numbers();
        for await (const _ of kept.values({ preventCancel: true })) break;
        log([cancels, kept.locked, await kept.getReader().read()]);
        const [erring, controller] = source();
        const reading = outcome(collect(erring));
        controller.error('failed');
        log([await reading, erring.locked]);

        // The pull that gave a chunk is over, and the next one made, before its read is seen.
        let pulls = 0;
        const pulled = new ReadableStream({ pull(given) { given.enqueue(++pulls); } }).values();
        log([await pulled.next(), await pulled.return(), pulls]);

        // Calls made without waiting take effect in order.
        const [queued] = numbers();
        const iterator = queued[Symbol.asyncIterator](), order = [];
        const calls = [iterator.next(), iterator.next(), iterator.return('end'), iterator.next(),
            iterator.return('again')];
        calls.forEach((call, index) => call.then(() => order.push(index)));
        log([await Promise.all(calls), order, cancels.at(-1), queued.locked]);
        const prototype = Object.getPrototypeOf(iterator);
        log([Object.prototype.toString.call(iterator), Reflect.ownKeys(prototype).length,
            prototype.next.length, prototype.return.length, Object.keys(prototype),
            Object.getPrototypeOf(prototype)
                === Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype),
            ReadableStream.prototype[Symbol.asyncIterator] === ReadableStream.prototype.values]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([[1, 2, 3], false, []]),
            json!([["none"], false, {"done": true}]),
            json!(["body", ["none", "none"], false]),
            json!([["none", "none"], false, {"value": 2, "done": false}]),
            json!([["rejected", "failed"], false]),
            json!([{"value": 1, "done": false}, {"done": true}, 2]),
            json!([
                [{"value": 1, "done": false}, {"value": 2, "done": false},
                    {"value": "end", "done": true}, {"done": true}, {"value": "again", "done": true}],
                [0, 1, 2, 3, 4],
                "end",
                false
            ]),
            json!([
                "[object ReadableStream AsyncIterator]",
                3,
                0,
                1,
                ["next", "return"],
                true,
                true
            ]),
        ]
    );
    Ok(())
}

#[test]
fn both_branches_of_a_tee_get_every_chunk() -> TestResult {
    let logged = streamed(
        r"
        const pulls = [], reasons = [];
        const [stream, controller] = source({
            pull() { pulls.push('pull'); },
            cancel(reason) { reasons.push(reason); return Promise.reject('refused'); },
        });
        const chunk = { shared: true };
        const [left, right] = stream.tee();
        log([stream.locked, left.locked, left instanceof ReadableStream]);
        const fast = left.getReader();
        controller.enqueue(chunk);
        controller.enqueue(2);
        const got = [await fast.read(), await fast.read()];
        // The branch that has read nothing holds both.
        const slow = right.getReader();
        log([got[0].value === chunk, got[1], (await slow.read()).value === chunk, await slow.read()]);
        const first = outcome(fast.cancel('a'));
        await turns();
        log([reasons, await fast.read()]);
        controller.enqueue(3);
        log([await slow.read()]);
        const second = outcome(slow.cancel('b'));
        log([await first, await second, reasons]);

        const [closing, closer] = source();
        const closed = closing.tee().map(collect);
        closer.enqueue(1);
        closer.close();
        log(await Promise.all(closed));
        const [erring, breaker] = source();
        const failed = erring.tee().map((branch) => outcome(collect(branch)));
        breaker.error('broken');
        log(await Promise.all(failed));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([true, false, true]),
            json!([true, {"value": 2, "done": false}, true, {"value": 2, "done": false}]),
            json!([[], {"done": true}]),
            json!([{"value": 3, "done": false}]),
            json!([
                ["rejected", "refused"],
                ["rejected", "refused"],
                [["a", "b"]]
            ]),
            json!([[1], [1]]),
            json!([["rejected", "broken"], ["rejected", "broken"]]),
        ]
    );
    Ok(())
}

#[test]
fn from_reads_sync_and_async_iterables_one_value_per_read() -> TestResult {
    let logged = streamed(
        r"
        const events = [];
        async function* asynchronous() {
            try { for (let value = 1; ; value++) { events.push(`next ${value}`); yield value; } }
            finally { events.push('finally'); }
        }
        const [counted] = [ReadableStream.from(asynchronous())];
        await turns();
        const reader = counted.getReader();
        events.push('read');
        events.push(await reader.read(), await reader.read());
        events.push(await outcome(reader.cancel('stop')));
        log(events);
        log([await collect(ReadableStream.from([Promise.resolve(1), 2])),
            await collect(ReadableStream.from(new Set(['a']))),
            await collect(ReadableStream.from(ReadableStream.from(['nested'])))]);

        // A value that rejects ends the iterator it came from, as `for await` does.
        const ended = [];
        const sync = (next) => ({ [Symbol.iterator]: () => ({ next,
            return(...given) { ended.push(given.length); return {}; } }) });
        log([await outcome(collect(ReadableStream.from(sync(() => ({ value: Promise.reject('bad'), done: false }))))),
            ended]);
        for (const next of [() => 1, () => { throw 'next'; }, async () => 1, async () => { throw 'async next'; }]) {
            const failure = await outcome(collect(ReadableStream.from({ [Symbol.asyncIterator]: () => ({ next }) })));
            log(typeof failure === 'string' ? failure.split(':')[0] : failure);
        }
        log([undefined, null, 1, 'text', {}, { [Symbol.iterator]: 1 }, { [Symbol.asyncIterator]: 1 },
            { [Symbol.iterator]: () => 1 }, { [Symbol.iterator]() { throw new RangeError('own'); } },
        ].map((value) => thrown(() => ReadableStream.from(value)).split(':')[0]));
        const cancelled = (iterator) =>
            outcome(ReadableStream.from({ [Symbol.asyncIterator]: () => iterator }).cancel('reason'));
        const given = [];
        log([await cancelled({}), (await cancelled({ return: 1 })).split(':')[0],
            (await cancelled({ return: () => 1 })).split(':')[0],
            await cancelled({ return: (reason) => { given.push(reason); return {}; } }), given]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["read", "next 1", "next 2", {"value": 1, "done": false},
                {"value": 2, "done": false}, "finally", "fulfilled"]),
            json!([[1, 2], ["a"], ["nested"]]),
            json!([["rejected", "bad"], [0]]),
            json!("TypeError"),
            json!(["rejected", "next"]),
            json!("TypeError"),
            json!(["rejected", "async next"]),
            json!([
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "TypeError",
                "RangeError"
            ]),
            json!([
                "fulfilled",
                "TypeError",
                "TypeError",
                "fulfilled",
                ["reason"]
            ]),
        ]
    );
    Ok(())
}

#[test]
fn a_size_function_may_use_the_stream_it_measures_for() -> TestResult {
    let logged = streamed(
        r"
        const measured = (act, size = 1) => {
            let acted = false;
            const made = source({ cancel() {} }, { highWaterMark: 5, size() {
                if (!acted) { acted = true; act(made); }
                return size;
            } });
            return made;
        };
        const [nested, first] = measured(([, controller]) => controller.enqueue('inner'));
        first.enqueue('outer');
        first.close();
        log(await collect(nested));
        const [closed, second] = measured(([, controller]) => controller.close());
        second.enqueue('late');
        log([await collect(closed), second.desiredSize]);
        const [cancelled, third] = measured(([stream]) => stream.cancel());
        third.enqueue('late');
        log([await collect(cancelled), third.desiredSize]);
        const [errored, fourth] = measured(([, controller]) => controller.error('own'));
        fourth.enqueue('late');
        log([await outcome(collect(errored)), fourth.desiredSize]);
        // A stream that has ended keeps its ending, whatever error follows.
        const [kept, fifth] = measured(([, controller]) => controller.error('own'), NaN);
        log([thrown(() => fifth.enqueue('late')).split(':')[0], await outcome(collect(kept))]);
        const [ended, sixth] = measured(([stream]) => stream.cancel(), NaN);
        log([thrown(() => sixth.enqueue('late')).split(':')[0], await collect(ended)]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["inner", "outer"]),
            json!([[], 0]),
            json!([[], 0]),
            json!([["rejected", "own"], null]),
            json!(["RangeError", ["rejected", "own"]]),
            json!(["RangeError", []]),
        ]
    );
    Ok(())
}

#[test]
fn a_long_queue_is_read_in_order() -> TestResult {
    let logged = streamed(
        r"
        const [stream, controller] = source();
        for (let chunk = 0; chunk < 20000; chunk++) controller.enqueue(chunk);
        controller.close();
        let expected = 0;
        for await (const chunk of stream) if (chunk === expected) expected++;
        log(expected);
        ",
    )?;
    assert_eq!(logged, [json!(20000)]);
    Ok(())
}

/// Keeps the built-ins a bundle needs after `poisonAll(owners, members, globals)`, which
/// makes every configurable property of the language's own objects and of `owners` throw
/// `'poisoned'` when it is read or called, does the same to `Object.prototype` for each of
/// `members`, and takes the language's globals and `globals` away.
///
/// `Promise.prototype.constructor` is left, because `await` in the bundle needs it;
/// `poisonConstructor()` poisons it too.
pub(super) const POISON: &str = r"
    const stringify = JSON.stringify, write = console.log, later = setTimeout;
    const { defineProperty, getOwnPropertyDescriptor } = Object;
    const { apply, ownKeys } = Reflect, { then } = Promise.prototype;
    const PromisePrototype = Promise.prototype, SavedTypeError = TypeError;
    const poison = () => { throw 'poisoned'; };
    const poisonAll = (owners, members, globals) => {
        owners = [Object, Object.prototype, Function.prototype, Reflect, Array, Array.prototype,
            Promise, Promise.prototype, Symbol, Number, Math, Error, TypeError, RangeError,
            Object.getPrototypeOf([][Symbol.iterator]()), Object.getPrototypeOf(async () => {}),
            Object.getPrototypeOf(async function* () {}), Object.getPrototypeOf(async function* () {}).prototype,
            Object.getPrototypeOf(Object.getPrototypeOf(async function* () {}).prototype), ...owners];
        globals = ['Promise', 'TypeError', 'RangeError', 'Symbol', 'Reflect', 'queueMicrotask',
            'Array', 'Error', 'Function', ...globals];
        const { prototype } = Object;
        // Index loops from here: the array iterator is poisoned too.
        for (let owner = 0; owner < owners.length; owner++) {
            const keys = ownKeys(owners[owner]);
            for (let index = 0; index < keys.length; index++) {
                if (owners[owner] === PromisePrototype && keys[index] === 'constructor') continue;
                const property = getOwnPropertyDescriptor(owners[owner], keys[index]);
                if (property.configurable) defineProperty(owners[owner], keys[index], property.get
                    ? { __proto__: null, get: poison, set: poison } : { __proto__: null, value: poison });
            }
        }
        // A name a record or a descriptor lacks must not be found here.
        for (let index = 0; index < members.length; index++)
            defineProperty(prototype, members[index],
                { __proto__: null, get: poison, set: poison, configurable: true });
        for (let index = 0; index < globals.length; index++) globalThis[globals[index]] = undefined;
    };
    const poisonConstructor = () =>
        defineProperty(PromisePrototype, 'constructor', { __proto__: null, value: poison });
";

#[test]
fn streams_loaded_after_a_bundle_patched_everything_still_work() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}{POISON}
        const asyncIterator = Symbol.asyncIterator;
        const unloaded = kinds();
        poisonAll([], ['value', 'get', 'set', 'writable', 'enumerable', 'configurable', 'promise',
            'resolve', 'reject', 'next', 'reader', 'error', 'size', 'pull', 'cancel', 'start',
            'mode', 'type', 'highWaterMark', 'preventCancel', 'controller', 'reason', '0', '1'], []);

        const out = {{ __proto__: null, unloaded, text: '', cancelled: '' }};
        const open = () => {{
            let controller;
            const stream = new ReadableStream({{ __proto__: null, start(given) {{ controller = given; }},
                cancel(reason) {{ out.cancelled += typeof reason === 'object' ? `|${{reason[0]}}${{reason[1]}}` : reason; }} }});
            controller.enqueue(1);
            controller.enqueue(2);
            return {{ __proto__: null, stream, controller }};
        }};
        const settle = (promise, step) => {{
            apply(then, promise, [step, (error) => {{ out.text += ` failed ${{error}}`; }}]);
        }};
        (async () => {{
            for await (const chunk of open().stream) {{ out.text += chunk; if (chunk === 2) break; }}
            let count = 3;
            const values = {{ __proto__: null, [asyncIterator]: () => ({{ __proto__: null,
                next: () => ({{ __proto__: null, value: count, done: count++ === 5 }}) }}) }};
            for await (const chunk of ReadableStream.from(values)) out.text += chunk;
            const reader = open().stream.getReader();
            reader.releaseLock();
            try {{ await reader.read(); }} catch (error) {{ out.released = error instanceof SavedTypeError; }}
            const erring = open();
            erring.controller.error('e');
            try {{ for await (const chunk of erring.stream); }} catch (error) {{ out.text += error; }}

            // An app that patches this breaks its own `await`, but no stream.
            poisonConstructor();
            const source = open(), branches = source.stream.tee();
            const left = branches[0].getReader(), right = branches[1].values();
            settle(left.read(), (read) => {{ out.text += `|${{read.done ? 'end' : read.value}}`; }});
            settle(right.next(), (read) => {{ out.text += `|${{read.value}}`; }});
            settle(right.next(), (read) => {{ out.text += `|${{read.value}}`; }});
            settle(right.return('r'), (read) => {{ out.text += `|${{read.value}}${{read.done}}`; }});
            settle(left.cancel('l'), () => {{ out.text += '|cancelled'; }});
            later(() => write(stringify(out)));
        }})();
        ",
    ))?;
    assert_eq!(
        logged,
        [json!({
            "unloaded": ["accessor", "accessor", "accessor"],
            "released": true,
            // Two chunks, two from the iterable, the error, then the tee: the cancelled
            // branch's read ends, and the other branch gets both chunks.
            "text": "1234e|end|1|2|cancelled|rtrue",
            "cancelled": "undefined|lr",
        })]
    );
    Ok(())
}
