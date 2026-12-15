//! `WritableStream`, `TransformStream`, the text encoding streams, the queuing strategies
//! and `ReadableStream`'s `pipeTo` and `pipeThrough` as `web/transforms.js` defines them, run
//! as whole bundles on the virtual clock. The expected values are the Streams and Encoding
//! standards'.

use super::web_globals::{GET, global, logged, shapes, tag};
use super::web_streams::{KINDS, POISON, REFUSED, heap_after, streamed};
use super::*;
use serde_json::{Value as Json, json};

/// `TRANSFORMS` names the nine globals that load together.
const TRANSFORMS: &str = r"
    const TRANSFORMS = ['WritableStream', 'WritableStreamDefaultWriter',
        'WritableStreamDefaultController', 'TransformStream', 'TransformStreamDefaultController',
        'TextEncoderStream', 'TextDecoderStream', 'CountQueuingStrategy',
        'ByteLengthQueuingStrategy'];
";

/// What using a writer after `releaseLock` throws.
const RELEASED: &str = "TypeError: The writer has been released";

/// [`streamed`] with [`TRANSFORMS`] and these helpers:
///
/// - `sink(hooks, strategy)` is `[stream, controller]` for `new WritableStream`;
/// - `numbers(...chunks)` is a stream that has those chunks and is closed;
/// - `gate()` is a promise with its `open(value)` and `fail(error)`.
fn piped(body: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    streamed(&format!(
        r"{TRANSFORMS}
        const sink = (hooks, strategy) => {{
            let controller;
            const stream = new WritableStream(
                {{ start(given) {{ controller = given; }}, ...hooks }}, strategy);
            return [stream, controller];
        }};
        const numbers = (...chunks) => {{
            const [stream, controller] = source();
            for (const chunk of chunks) controller.enqueue(chunk);
            controller.close();
            return stream;
        }};
        const gate = () => {{
            let open, fail;
            const promise = new Promise((resolve, reject) => {{ open = resolve; fail = reject; }});
            return Object.assign(promise, {{ open, fail }});
        }};
        {body}"
    ))
}

#[test]
fn the_transform_globals_have_the_standard_shape() -> TestResult {
    let (get, global) = (GET, global());
    // The comma expression reads one first, which loads the file.
    let shapes = shapes(&format!(
        "(() => {{ {TRANSFORMS} TransformStream; return TRANSFORMS; }})()"
    ))?;
    let shape = |name: &str, length: u32, members: Json| {
        json!({
            "property": global, "name": name, "length": length, "tag": tag(name),
            "members": members, "statics": {}, "enumerable": [],
        })
    };
    let expected = [
        (
            "WritableStream",
            0,
            json!({"locked": get, "abort": 0, "close": 0, "getWriter": 0}),
        ),
        (
            "WritableStreamDefaultWriter",
            1,
            json!({
                "closed": get, "desiredSize": get, "ready": get, "abort": 0, "close": 0,
                "releaseLock": 0, "write": 0,
            }),
        ),
        (
            "WritableStreamDefaultController",
            0,
            json!({"signal": get, "error": 0}),
        ),
        (
            "TransformStream",
            0,
            json!({"readable": get, "writable": get}),
        ),
        (
            "TransformStreamDefaultController",
            0,
            json!({"desiredSize": get, "enqueue": 0, "error": 0, "terminate": 0}),
        ),
        (
            "TextEncoderStream",
            0,
            json!({"encoding": get, "readable": get, "writable": get}),
        ),
        (
            "TextDecoderStream",
            0,
            json!({
                "encoding": get, "fatal": get, "ignoreBOM": get, "readable": get, "writable": get,
            }),
        ),
        (
            "CountQueuingStrategy",
            1,
            json!({"highWaterMark": get, "size": get}),
        ),
        (
            "ByteLengthQueuingStrategy",
            1,
            json!({"highWaterMark": get, "size": get}),
        ),
    ];
    for (name, length, members) in expected {
        assert_eq!(shapes[name], shape(name, length, members), "{name}");
    }
    Ok(())
}

#[test]
fn reading_one_transform_global_replaces_all_nine_and_leaves_the_readable_ones() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}{TRANSFORMS}
        const count = (names) => kinds(names).join();
        log([count(TRANSFORMS), count()]);
        const type = TextDecoderStream;
        log([count(TRANSFORMS), count(), type === TextDecoderStream]);
        // The readable side is the class that the first read of the global then gives.
        const {{ readable }} = new TransformStream();
        log([count(), readable instanceof ReadableStream, count()]);"
    ))?;
    let all = |kind: &str, count: usize| vec![kind; count].join(",");
    assert_eq!(
        logged,
        [
            json!([all("accessor", 9), all("accessor", 3)]),
            json!([all("data", 9), all("accessor", 3), true]),
            json!([all("accessor", 3), true, all("data", 3)]),
        ]
    );
    Ok(())
}

#[test]
fn a_mock_of_a_transform_global_wins_and_loads_nothing() -> TestResult {
    let logged = piped(
        r"
        class Mock {}
        globalThis.TransformStream = Mock;
        globalThis.ReadableStream = Mock;
        delete globalThis.CountQueuingStrategy;
        log([TransformStream === Mock, kinds(TRANSFORMS), kinds()]);
        const { writable, readable } = new TextEncoderStream();
        log([TransformStream === Mock, ReadableStream === Mock, kinds(TRANSFORMS), kinds()]);
        // What the mocks replaced still works underneath.
        const writer = writable.getWriter();
        writer.write('a');
        log([writable instanceof WritableStream, readable instanceof Mock,
            (await readable.getReader().read()).value.join()]);
        ",
    )?;
    let mocked = |kind: &str| json!([kind, kind, kind, "data", kind, kind, kind, "absent", kind]);
    assert_eq!(
        logged,
        [
            json!([true, mocked("accessor"), ["data", "accessor", "accessor"]]),
            json!([true, true, mocked("data"), ["data", "accessor", "accessor"]]),
            json!([true, false, "97"]),
        ]
    );
    Ok(())
}

#[test]
fn a_readable_stream_pipes_to_nothing_before_a_writable_stream_exists() -> TestResult {
    let logged = piped(
        r"
        const stream = numbers(1);
        const lookalike = { locked: false, getWriter() {}, abort() {}, close() {} };
        const refused = async () => log([await outcome(stream.pipeTo(lookalike)),
            thrown(() => stream.pipeThrough({ writable: lookalike, readable: stream })),
            stream.locked].map((value) => String(value).split(':')[0]));
        await refused();
        log(kinds(TRANSFORMS).includes('data'));
        const { writable, readable } = new TransformStream();
        await refused();
        log(await collect(stream.pipeThrough({ writable, readable })));
        ",
    )?;
    let refused = json!(["TypeError", "TypeError", "false"]);
    assert_eq!(logged, [refused.clone(), json!(false), refused, json!([1])]);
    Ok(())
}

#[test]
fn a_transform_load_that_runs_out_of_stack_is_tried_again() -> TestResult {
    let logged = piped(
        r"
        let failed = 0, intact = true, loaded;
        // Reads the global where the stack has run out, then once in each frame on the way
        // back until a load has room.
        const dive = () => {
            try { dive(); } catch (_) {}
            if (loaded !== undefined) return;
            try { TransformStream; loaded = kinds(TRANSFORMS); }
            catch (_) { failed++; intact &&= kinds(TRANSFORMS).every((kind) => kind === 'accessor'); }
        };
        dive();
        log([failed > 0, intact, loaded.every((kind) => kind === 'data'),
            await collect(numbers(1, 2).pipeThrough(new TransformStream()))]);
        ",
    )?;
    assert_eq!(logged, [json!([true, true, true, [1, 2]])]);
    Ok(())
}

#[test]
fn a_sink_gets_one_call_at_a_time_and_a_slow_one_shows_as_backpressure() -> TestResult {
    let logged = piped(
        r"
        const events = [], gates = [gate(), gate()];
        const hooks = {
            start(given) { events.push(['start', given.signal.aborted]); return gates[0]; },
            write(chunk, given) {
                events.push(['write', chunk, this === hooks, given instanceof WritableStreamDefaultController]);
                return gates[1];
            },
            close(...given) { events.push(['close', this === hooks, given.length]); },
        };
        const stream = new WritableStream(hooks, { highWaterMark: 2 });
        const writer = stream.getWriter();
        log([stream.locked, writer.desiredSize, await outcome(writer.ready)]);
        const first = outcome(writer.write('a')), second = outcome(writer.write('b'));
        const full = writer.ready;
        let open = false;
        full.then(() => { open = true; });
        await turns();
        // Nothing is written before the start is over, and both chunks count until they are.
        log([events.splice(0), writer.desiredSize, open]);
        gates[0].open();
        await turns();
        log([events.splice(0), writer.desiredSize, open]);
        const closing = outcome(writer.close());
        log([await outcome(writer.ready), (await outcome(writer.write('late')))]);
        gates[1].open('ignored');
        log([await first, await second, await closing, await outcome(writer.closed), events,
            writer.desiredSize, writer.ready === full]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([true, 2, "fulfilled"]),
            json!([[["start", false]], 0, false]),
            json!([[["write", "a", true, true]], 0, false]),
            json!(["fulfilled", REFUSED]),
            json!([
                "fulfilled",
                "fulfilled",
                "fulfilled",
                "fulfilled",
                [["write", "b", true, true], ["close", true, 0]],
                0,
                true
            ]),
        ]
    );
    Ok(())
}

#[test]
fn a_sink_that_fails_errors_the_stream_and_everything_that_waits() -> TestResult {
    let logged = piped(
        r"
        const failing = { write() { throw 'write'; }, close() { return Promise.reject('close'); } };
        const [stream, controller] = sink(failing);
        const writer = stream.getWriter();
        const writes = [writer.write(1), writer.write(2), writer.close()];
        log(await Promise.all([...writes, writer.closed, writer.ready, writer.write(3)].map(outcome)));
        log([writer.desiredSize, await outcome(writer.abort('late'))]);
        controller.error('ignored');
        log([await outcome(writer.closed), controller.signal.aborted]);

        const closing = sink(failing)[0].getWriter();
        log([await outcome(closing.close()), await outcome(closing.closed)]);
        const [erring, own] = sink({});
        own.error('own');
        own.error('ignored');
        const late = erring.getWriter();
        log([await outcome(late.ready), await outcome(late.closed), await outcome(late.write(1))]);
        const start = new WritableStream({ start: () => Promise.reject('start') }).getWriter();
        log([await outcome(start.write(1)), await outcome(start.closed)]);
        // A size that is refused fails its own write too.
        for (const size of [() => -1, () => { throw 'size'; }]) {
            const measured = new WritableStream({}, { size }).getWriter();
            const failure = await outcome(measured.write(1));
            log([typeof failure === 'string' ? failure.split(':')[0] : failure,
                measured.desiredSize]);
        }
        ",
    )?;
    let rejected = |reason: &str| json!(["rejected", reason]);
    assert_eq!(
        logged,
        [
            // `ready` had let the close through, and a write after it is refused at once.
            json!([
                rejected("write"),
                rejected("write"),
                rejected("write"),
                rejected("write"),
                "fulfilled",
                REFUSED
            ]),
            json!([null, "fulfilled"]),
            json!([rejected("write"), false]),
            json!([rejected("close"), rejected("close")]),
            json!([rejected("own"), rejected("own"), rejected("own")]),
            json!([rejected("start"), rejected("start")]),
            json!(["RangeError", null]),
            json!([rejected("size"), null]),
        ]
    );
    Ok(())
}

#[test]
fn an_abort_waits_for_the_running_write_and_tells_the_sink_once() -> TestResult {
    let logged = piped(
        r"
        const events = [], writing = gate();
        const [stream, controller] = sink({
            write: () => writing,
            close() { events.push('close'); },
            abort(reason) { events.push(['abort', reason]); return Promise.resolve('ignored'); },
        });
        controller.signal.addEventListener('abort', () => events.push(['signal', controller.signal.reason]));
        const writer = stream.getWriter();
        await turns();
        const writes = [writer.write(1), writer.write(2)].map(outcome);
        const aborting = writer.abort('why');
        log([writer.abort('again') === aborting, events.splice(0), writer.desiredSize,
            await outcome(writer.ready)]);
        await turns();
        log(events);
        writing.open();
        // The write that ran is done; the one that waited is not.
        log([...await Promise.all(writes), await outcome(aborting), await outcome(writer.closed), events]);

        const failing = new WritableStream({ abort() { throw 'sink'; } });
        log([await outcome(failing.abort('why')), await outcome(failing.getWriter().closed)]);
        // An abort after an error gets the error, once the running write is done.
        const stuck = gate();
        const [errored, erring] = sink({ write: () => stuck, abort() { events.push('never'); } });
        const last = errored.getWriter();
        await turns();
        last.write(1);
        erring.error('first');
        let waits = true;
        const late = outcome(last.abort('second')).then((result) => { waits = false; return result; });
        await turns();
        log(waits);
        stuck.open();
        log([await late, events.includes('never')]);
        const closed = new WritableStream();
        await closed.close();
        log([await outcome(closed.abort()), (await outcome(closed.close())).split(':')[0]]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([true, [["signal", "why"]], null, ["rejected", "why"]]),
            json!([]),
            json!([
                "fulfilled",
                ["rejected", "why"],
                "fulfilled",
                ["rejected", "why"],
                [["abort", "why"]]
            ]),
            json!([["rejected", "sink"], ["rejected", "why"]]),
            json!(true),
            json!([["rejected", "first"], false]),
            json!(["fulfilled", "TypeError"]),
        ]
    );
    Ok(())
}

#[test]
fn a_released_writer_is_refused_and_the_stream_takes_another() -> TestResult {
    let logged = piped(
        r"
        const written = [];
        const [stream] = sink({ write(chunk) { written.push(chunk); } });
        const first = stream.getWriter();
        log([thrown(() => stream.getWriter()), await outcome(stream.close()), await outcome(stream.abort())]);
        const kept = outcome(first.write('kept'));
        first.releaseLock();
        first.releaseLock();
        log([stream.locked, thrown(() => first.desiredSize),
            await Promise.all([first.closed, first.ready, first.write(1), first.close(), first.abort()].map(outcome))]);
        const second = new WritableStreamDefaultWriter(stream);
        log([await kept, await outcome(second.write('next')), written]);
        ",
    )?;
    let locked = "TypeError: The stream is locked to a writer";
    assert_eq!(
        logged,
        [
            json!([locked, locked, locked]),
            json!([false, RELEASED, vec![RELEASED; 5]]),
            json!(["fulfilled", "fulfilled", ["kept", "next"]]),
        ]
    );
    Ok(())
}

#[test]
fn a_size_function_may_use_the_stream_it_measures_for() -> TestResult {
    let logged = piped(
        r"
        const measured = async (act) => {
            let writer, acted = false;
            const [stream, controller] = sink({}, { size() {
                if (!acted) { acted = true; act(writer, controller); }
                return 1;
            } });
            writer = stream.getWriter();
            const failure = await outcome(writer.write('outer'));
            log(failure);
        };
        await measured((writer) => writer.write('inner'));
        await measured((writer) => writer.releaseLock());
        await measured((writer) => writer.close());
        await measured((writer, controller) => controller.error('own'));
        await measured((writer) => { writer.abort('aborted').catch(() => {}); });
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!("fulfilled"),
            json!(RELEASED),
            json!(REFUSED),
            json!(["rejected", "own"]),
            json!(["rejected", "aborted"]),
        ]
    );
    Ok(())
}

#[test]
fn transform_constructor_arguments_are_checked_as_the_standard_orders_them() -> TestResult {
    let logged = piped(
        r"
        const order = [];
        const spy = (prefix, names) => Object.defineProperties({}, Object.fromEntries(names.map((name) =>
            [name, { get() { order.push(prefix + name); } }])));
        new WritableStream(spy('', ['write', 'type', 'start', 'close', 'abort']), spy('', ['size', 'highWaterMark']));
        log(order.splice(0));
        new TransformStream(spy('', ['writableType', 'transform', 'start', 'readableType', 'flush', 'cancel']),
            spy('w.', ['size', 'highWaterMark']), spy('r.', ['size', 'highWaterMark']));
        log(order.splice(0));
        new TextDecoderStream(undefined, spy('', ['ignoreBOM', 'fatal']));
        log(order.splice(0));
        const stream = new ReadableStream(), options = spy('', ['signal', 'preventClose', 'preventCancel', 'preventAbort']);
        stream.pipeThrough({ get writable() { order.push('writable'); return new WritableStream(); },
            get readable() { order.push('readable'); return new ReadableStream(); } }, options);
        log(order.splice(0));
        log([() => new WritableStream(null), () => new WritableStream({ type: 'bytes' }),
            () => new WritableStream({ write: 1 }), () => new WritableStream({ abort: null }),
            () => new WritableStream({}, { highWaterMark: -1 }), () => new WritableStream({}, { size: 1 }),
            () => new WritableStream({ start() { throw new Error('start'); } }),
            () => new TransformStream(1), () => new TransformStream({ readableType: 'bytes' }),
            () => new TransformStream({ writableType: 'bytes' }), () => new TransformStream({ flush: 1 }),
            () => new TransformStream({}, { highWaterMark: NaN }),
            () => new TransformStream({}, {}, { highWaterMark: 'x' }),
            () => new TransformStream({ start() { throw new Error('start'); } }),
            () => new WritableStreamDefaultController(), () => new TransformStreamDefaultController(),
            () => new WritableStreamDefaultWriter({}), () => TransformStream(),
            () => new TextDecoderStream('utf-16'), () => new TextDecoderStream(Symbol()),
            () => new TextDecoderStream('utf-8', 1),
            () => new CountQueuingStrategy(), () => new ByteLengthQueuingStrategy({}),
        ].map((step) => thrown(step).split(':')[0]).join(' '));
        const getter = (type, key) => Object.getOwnPropertyDescriptor(type.prototype, key).get;
        log([() => getter(TransformStream, 'readable').call({}), () => getter(TextEncoderStream, 'encoding').call({}),
            () => getter(TextDecoderStream, 'encoding').call({}), () => getter(CountQueuingStrategy, 'size').call({}),
            () => getter(WritableStreamDefaultController, 'signal').call({}),
        ].map((step) => thrown(step).split(':')[0]).join(' '));
        // What returns a promise never throws.
        for (const call of [() => WritableStream.prototype.abort.call({}),
            () => WritableStream.prototype.close.call({}), () => ReadableStream.prototype.pipeTo.call({}),
            () => getter(WritableStreamDefaultWriter, 'ready').call({}),
            () => getter(WritableStreamDefaultWriter, 'closed').call({}),
            () => WritableStreamDefaultWriter.prototype.write.call({}),
            () => new ReadableStream().pipeTo(new WritableStream(), { signal: {} }),
            () => new ReadableStream().pipeTo(new WritableStream(), { signal: null }),
            () => new ReadableStream().pipeTo()])
            order.push((await outcome(call())).split(':')[0]);
        log(order.join(' '));
        ",
    )?;
    let type_errors = |count: usize| vec!["TypeError"; count].join(" ");
    assert_eq!(
        logged,
        [
            json!([
                "highWaterMark",
                "size",
                "abort",
                "close",
                "start",
                "type",
                "write"
            ]),
            json!([
                "w.highWaterMark",
                "w.size",
                "r.highWaterMark",
                "r.size",
                "cancel",
                "flush",
                "readableType",
                "start",
                "transform",
                "writableType"
            ]),
            json!(["fatal", "ignoreBOM"]),
            json!([
                "readable",
                "writable",
                "preventAbort",
                "preventCancel",
                "preventClose",
                "signal"
            ]),
            json!(
                "TypeError RangeError TypeError TypeError RangeError TypeError Error \
                 TypeError RangeError RangeError TypeError RangeError RangeError Error \
                 TypeError TypeError TypeError TypeError RangeError TypeError TypeError \
                 TypeError TypeError"
            ),
            json!(type_errors(5)),
            json!(type_errors(9)),
        ]
    );
    Ok(())
}

#[test]
fn the_queuing_strategies_measure_chunks_and_share_their_size_functions() -> TestResult {
    let logged = piped(
        r"
        const count = new CountQueuingStrategy({ highWaterMark: '3' }),
            bytes = new ByteLengthQueuingStrategy({ highWaterMark: 10 });
        log([count.highWaterMark, bytes.highWaterMark, count.size('abc'), bytes.size(new Uint8Array(4)),
            count.size === new CountQueuingStrategy({ highWaterMark: 1 }).size,
            bytes.size === new ByteLengthQueuingStrategy({ highWaterMark: 1 }).size,
            count.size.name, count.size.length, bytes.size.name, bytes.size.length,
            'prototype' in count.size, Number.isNaN(new CountQueuingStrategy({ highWaterMark: 'x' }).highWaterMark)]);
        const [, controller] = source({}, bytes);
        controller.enqueue(new Uint8Array(4));
        controller.enqueue(new ArrayBuffer(8));
        log(controller.desiredSize);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([3, 10, 1, 4, true, true, "size", 0, "size", 1, false, true]),
            json!(-2),
        ]
    );
    Ok(())
}

#[test]
fn a_transformer_is_called_in_order_and_may_give_any_number_of_chunks() -> TestResult {
    let logged = piped(
        r"
        const events = [];
        const transformer = {
            start(controller) { events.push(['start', this === transformer]); controller.enqueue('head'); },
            async transform(chunk, controller) {
                events.push(['transform', chunk, controller.desiredSize]);
                for (let count = 0; count < chunk; count++) controller.enqueue(chunk * 10 + count);
            },
            flush(controller) { events.push(['flush', this === transformer]); controller.enqueue('tail'); },
            cancel() { events.push('never'); },
        };
        const stream = new TransformStream(transformer);
        const writer = stream.writable.getWriter();
        const done = [writer.write(0), writer.write(2), writer.write(1), writer.close()].map(outcome);
        log([await collect(stream.readable), events, await Promise.all(done)]);
        // Without a transformer, chunks pass as they are.
        const chunk = {}, plain = new TransformStream();
        plain.writable.getWriter().write(chunk);
        log((await plain.readable.getReader().read()).value === chunk);
        // A subclass, as the AI packages make them.
        class Doubling extends TransformStream {
            constructor() { super({ transform(chunk, controller) { controller.enqueue(chunk * 2); } }); }
        }
        log(await collect(numbers(1, 2).pipeThrough(new Doubling())));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                ["head", 20, 21, 10, "tail"],
                [
                    ["start", true],
                    ["transform", 0, 0],
                    ["transform", 2, 0],
                    ["transform", 1, 0],
                    ["flush", true]
                ],
                vec!["fulfilled"; 4]
            ]),
            json!(true),
            json!([2, 4]),
        ]
    );
    Ok(())
}

#[test]
fn a_transform_ends_both_sides_however_it_ends() -> TestResult {
    let logged = piped(
        r"
        const ends = async (transformer, act) => {
            let controller;
            const stream = new TransformStream({ start(given) { controller = given; }, ...transformer });
            const reader = stream.readable.getReader(), writer = stream.writable.getWriter();
            const results = [reader.closed, writer.closed, act({ reader, writer, controller })].map(outcome);
            log((await Promise.all(results)).map((result) =>
                typeof result === 'string' ? result.split(':')[0] : result));
        };
        await ends({ transform() { throw 'transform'; } }, ({ writer, reader }) => { reader.read().catch(() => {}); return writer.write(1); });
        await ends({ async transform() { throw 'async'; } }, ({ writer, reader }) => { reader.read().catch(() => {}); return writer.write(1); });
        await ends({ flush() { throw 'flush'; } }, ({ writer }) => writer.close());
        await ends({}, ({ controller, writer }) => { controller.error('error'); return writer.write(1); });
        await ends({}, ({ controller, writer }) => { controller.terminate(); return writer.write(1); });
        await ends({}, ({ writer }) => writer.close());
        const calls = [];
        const cancel = (reason) => { calls.push(reason); };
        await ends({ cancel }, ({ reader }) => reader.cancel('cancelled'));
        await ends({ cancel }, ({ writer }) => writer.abort('aborted'));
        await ends({ cancel() { throw 'refused'; } }, ({ reader }) => reader.cancel('cancelled'));
        await ends({ cancel() { throw 'refused'; } }, ({ writer }) => writer.abort('aborted'));
        // Only the first of the two ends runs the transformer's cancel.
        await ends({ cancel }, ({ reader, writer }) => { writer.abort('first'); return reader.cancel('second'); });
        log(calls);
        // The other end waits for it, and ends as it does.
        const cancelling = gate(), settled = [];
        const { readable, writable } = new TransformStream({ cancel: () => cancelling });
        await turns();
        const both = [readable.cancel('first'), writable.abort('second')].map(outcome);
        for (const end of both) end.then(() => settled.push('early'));
        await turns();
        log(settled);
        cancelling.fail('refused');
        log(await Promise.all(both));
        ",
    )?;
    let rejected = |reason: &str| json!(["rejected", reason]);
    let same = |reason: &str| json!(vec![rejected(reason); 3]);
    assert_eq!(
        logged,
        [
            same("transform"),
            same("async"),
            same("flush"),
            same("error"),
            json!(["fulfilled", "TypeError", "TypeError"]),
            json!(["fulfilled", "fulfilled", "fulfilled"]),
            json!(["fulfilled", rejected("cancelled"), "fulfilled"]),
            json!([rejected("aborted"), rejected("aborted"), "fulfilled"]),
            json!(["fulfilled", rejected("refused"), rejected("refused")]),
            json!([
                rejected("refused"),
                rejected("aborted"),
                rejected("refused")
            ]),
            json!(["fulfilled", rejected("first"), "fulfilled"]),
            json!(["cancelled", "aborted", "second"]),
            json!([]),
            json!([rejected("refused"), rejected("refused")]),
        ]
    );
    Ok(())
}

#[test]
fn a_write_during_the_transformers_cancel_fails_with_the_cancels_reason() -> TestResult {
    let logged = piped(
        r"
        const cancelling = gate(), given = [];
        const { writable, readable } = new TransformStream({
            transform(chunk) { given.push(chunk); }, cancel: () => cancelling,
        }, undefined, { highWaterMark: 1 });
        await turns();
        const cancelled = outcome(readable.cancel('reason'));
        const written = outcome(writable.getWriter().write('late'));
        await turns();
        cancelling.open();
        log([await written, await cancelled, given]);
        ",
    )?;
    assert_eq!(logged, [json!([["rejected", "reason"], "fulfilled", []])]);
    Ok(())
}

#[test]
fn a_transform_whose_reader_has_stopped_does_not_go_on_pulling_its_source() -> TestResult {
    let logged = piped(
        r"
        let pulls = 0, transforms = 0;
        const endless = new ReadableStream({ pull(controller) { controller.enqueue(++pulls); } });
        const counting = () => new TransformStream({
            transform(chunk, controller) { transforms++; controller.enqueue(chunk); } });
        const reader = endless.pipeThrough(counting()).pipeThrough(counting()).getReader();
        await turns();
        // Nobody has asked for a chunk, so each queue on the way has filled up and no more.
        const idle = [pulls, transforms];
        for (let count = 0; count < 10; count++) await reader.read();
        await turns();
        const after = [pulls, transforms];
        await turns();
        log([idle, after, pulls === after[0], transforms === after[1]]);
        const { value } = await reader.read();
        log(value);
        ",
    )?;
    assert_eq!(logged, [json!([[3, 1], [13, 21], true, true]), json!(11)]);
    Ok(())
}

#[test]
fn a_pipe_ends_the_other_side_unless_told_not_to() -> TestResult {
    let logged = piped(
        r"
        const ends = async (act, options, hooks = {}) => {
            const events = [];
            const [from, controller] = source({ cancel(reason) { events.push(['cancel', reason]); } });
            const [to, sinking] = sink({ write(chunk) { events.push(chunk); }, close() { events.push('close'); },
                abort(reason) { events.push(['abort', reason]); }, ...hooks });
            controller.enqueue(1);
            controller.enqueue(2);
            const piping = outcome(from.pipeTo(to, options));
            const locked = from.locked && to.locked;
            await turns();
            act(controller, sinking);
            log([await piping, events, locked, from.locked || to.locked]);
        };
        const close = (controller) => { controller.enqueue(3); controller.close(); };
        const fail = (controller) => controller.error('source');
        const refuse = (_, sinking) => sinking.error('sink');
        await ends(close);
        await ends(close, { preventClose: true });
        await ends(fail);
        await ends(fail, { preventAbort: true });
        await ends(refuse);
        await ends(refuse, { preventCancel: true });
        // What ending the other side throws replaces the error.
        await ends(fail, undefined, { abort() { throw 'abort'; } });
        await ends(close, undefined, { close() { throw 'close'; } });

        // Both ends can have ended before the pipe starts.
        const gone = new WritableStream();
        gone.close();
        const [kept] = source({ cancel(reason) { log(['cancelled', reason.name]); } });
        log((await outcome(kept.pipeTo(gone))).split(':')[0]);
        const busy = new WritableStream(), free = numbers(1);
        busy.getWriter();
        log([await outcome(free.pipeTo(busy)), free.locked, thrown(() => {
            const taken = numbers(1);
            taken.getReader();
            taken.pipeThrough(new TransformStream());
        })]);
        const lent = numbers(1), options = { signal: {} };
        log([(await outcome(lent.pipeTo(new WritableStream(), options))).split(':')[0],
            thrown(() => lent.pipeThrough(new TransformStream(), options)).split(':')[0], lent.locked]);
        ",
    )?;
    let rejected = |reason: &str| json!(["rejected", reason]);
    assert_eq!(
        logged,
        [
            json!(["fulfilled", [1, 2, 3, "close"], true, false]),
            json!(["fulfilled", [1, 2, 3], true, false]),
            json!([rejected("source"), [1, 2, ["abort", "source"]], true, false]),
            json!([rejected("source"), [1, 2], true, false]),
            json!([rejected("sink"), [1, 2, ["cancel", "sink"]], true, false]),
            json!([rejected("sink"), [1, 2], true, false]),
            json!([rejected("abort"), [1, 2], true, false]),
            json!([rejected("close"), [1, 2, 3], true, false]),
            json!(["cancelled", "TypeError"]),
            json!("TypeError"),
            json!([
                "TypeError: The stream is locked to a writer",
                false,
                "TypeError: The stream is locked to a reader"
            ]),
            json!(["TypeError", "TypeError", false]),
        ]
    );
    Ok(())
}

#[test]
fn a_pipe_finishes_the_chunks_it_has_read_before_it_ends() -> TestResult {
    let logged = piped(
        r"
        const written = [], writing = gate();
        const [from, controller] = source({ cancel() { written.push('cancel'); } });
        const [to] = sink({ write(chunk) { written.push(chunk); return writing; },
            abort(reason) { written.push(['abort', reason]); } }, { highWaterMark: 4 });
        const piping = outcome(from.pipeTo(to));
        await turns();
        controller.enqueue(1);
        // The sink is never called from inside the source's own `enqueue`.
        log(written);
        controller.enqueue(2);
        await turns();
        controller.error('failed');
        await turns();
        log([written, from.locked]);
        writing.open();
        log([await piping, written]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([]),
            json!([[1], true]),
            json!([["rejected", "failed"], [1, 2, ["abort", "failed"]]]),
        ]
    );
    Ok(())
}

#[test]
fn a_signal_stops_a_pipe_whatever_the_app_does_with_the_signals_events() -> TestResult {
    let logged = piped(
        r"
        const open = (options) => {
            const events = [];
            const from = new ReadableStream({ cancel(reason) { events.push(['cancel', reason]); } });
            const to = new WritableStream({ abort(reason) { events.push(['abort', reason]); } });
            return { events, from, to, piping: outcome(from.pipeTo(to, options)) };
        };
        const aborter = new AbortController(), { signal } = aborter;
        signal.addEventListener('abort', (event) => event.stopImmediatePropagation());
        const pipes = [open({ signal }), open({ signal, preventAbort: true }),
            open({ signal, preventCancel: true })];
        // Not an abort, though it looks like one to a listener.
        signal.dispatchEvent(new Event('abort'));
        await turns();
        log(pipes.map(({ events, from }) => [events, from.locked]));
        aborter.abort('stop');
        for (const { events, from, to, piping } of pipes) log([await piping, events, from.locked || to.locked]);
        const late = open({ signal });
        log([await late.piping, late.events]);
        // A pipe that is over does not hear the signal any more.
        const unused = new AbortController(), [to, controller] = sink({});
        await numbers(1).pipeTo(to, { signal: unused.signal, preventClose: true });
        unused.abort();
        log([controller.signal.aborted, await outcome(to.getWriter().write(2))]);
        log((await outcome(new ReadableStream().pipeTo(new WritableStream(),
            { signal: AbortSignal.abort() }))).split(':')[0]);
        ",
    )?;
    let stop = json!(["rejected", "stop"]);
    let both = json!([["abort", "stop"], ["cancel", "stop"]]);
    assert_eq!(
        logged,
        [
            json!([[[], true], [[], true], [[], true]]),
            json!([stop, both, false]),
            json!([stop, [["cancel", "stop"]], false]),
            json!([stop, [["abort", "stop"]], false]),
            json!([stop, both]),
            json!([false, "fulfilled"]),
            json!("AbortError"),
        ]
    );
    Ok(())
}

#[test]
fn a_signal_that_lives_long_keeps_nothing_of_the_pipes_it_was_given_to() {
    let heap = |pipes: usize| {
        heap_after(&format!(
            "globalThis.aborter = new AbortController();
             (async () => {{
                 for (let count = 0; count < {pipes}; count++)
                     await new ReadableStream({{ start(controller) {{ controller.close(); }} }})
                         .pipeTo(new WritableStream(), {{ signal: aborter.signal }});
             }})();"
        ))
    };
    let (few, many) = (heap(10), heap(400));
    // 390 pipes that stayed would keep about 2.8 MB.
    assert!(many - few < 200_000, "{few} -> {many}");
}

/// The shape of a streamed AI reply: bytes cut anywhere, decoded, split into events, parsed
/// and read twice.
const REPLY: &str = r"
    const opened = (hooks) => {
        const [bytes, controller] = source(hooks);
        const encoder = new TextEncoder();
        const send = (text) => { for (const byte of encoder.encode(text)) controller.enqueue(new Uint8Array([byte])); };
        let rest = '';
        const events = bytes.pipeThrough(new TextDecoderStream()).pipeThrough(new TransformStream({
            transform(text, controller) {
                const lines = (rest + text).split('\n\n');
                rest = lines.pop();
                for (const line of lines) controller.enqueue(line.slice('data: '.length));
            },
        }));
        const parts = events.pipeThrough(new TransformStream({
            transform(data, controller) {
                if (data === '[DONE]') controller.terminate();
                else controller.enqueue(JSON.parse(data).text);
            },
        }));
        return { controller, send, parts };
    };
";

#[test]
fn a_streamed_reply_is_decoded_split_parsed_and_read_twice() -> TestResult {
    let logged = piped(&format!(
        r#"{REPLY}
        const cancelled = [];
        const {{ send, parts }} = opened({{ cancel(reason) {{ cancelled.push(reason.name); }} }});
        const [shown, kept] = parts.tee();
        const reading = [collect(shown), collect(kept)];
        send('data: {{"text":"né€"}}\n\nda');
        await turns();
        send('ta: {{"text":"😀"}}\n\ndata: [DONE]\n\n');
        log(await Promise.all(reading));
        await turns();
        // The connection is not left open once the reply has said that it is over.
        log(cancelled);
        "#
    ))?;
    assert_eq!(
        logged,
        [json!([["né€", "😀"], ["né€", "😀"]]), json!(["TypeError"])]
    );
    Ok(())
}

#[test]
fn an_error_goes_down_a_chain_of_pipes_and_a_cancel_goes_up_it() -> TestResult {
    let logged = piped(&format!(
        r#"{REPLY}
        const broken = opened();
        const [left, right] = broken.parts.tee();
        const reading = [left, right].map((branch) => outcome(collect(branch)));
        broken.send('data: {{"text":"half"}}\n\n');
        await turns();
        broken.controller.error('connection lost');
        log(await Promise.all(reading));

        const reasons = [];
        const stopped = opened({{ cancel(reason) {{ reasons.push(reason); }} }});
        const reader = stopped.parts.getReader();
        stopped.send('data: {{"text":"first"}}\n\n');
        log([await reader.read(), await outcome(reader.cancel('seen enough'))]);
        await turns();
        log([reasons, thrown(() => stopped.controller.enqueue(1))]);
        const loop = opened({{ cancel(reason) {{ reasons.push(reason ?? 'none'); }} }});
        loop.send('data: {{"text":"first"}}\n\n');
        for await (const _ of loop.parts) break;
        await turns();
        log(reasons);

        // What a stage throws goes both ways.
        const malformed = opened({{ cancel(reason) {{ reasons.push(reason.name); }} }});
        malformed.send('data: nonsense\n\n');
        log((await outcome(collect(malformed.parts))).split(':')[0]);
        await turns();
        log(reasons);
        "#
    ))?;
    assert_eq!(
        logged,
        [
            json!([
                ["rejected", "connection lost"],
                ["rejected", "connection lost"]
            ]),
            json!([{"value": "first", "done": false}, "fulfilled"]),
            json!([["seen enough"], REFUSED]),
            json!(["seen enough", "none"]),
            json!("SyntaxError"),
            json!(["seen enough", "none", "SyntaxError"]),
        ]
    );
    Ok(())
}

#[test]
fn text_is_decoded_the_same_however_the_bytes_are_cut() -> TestResult {
    let logged = piped(
        r"
        const decoded = (bytes, size, options, type = (view) => view) => {
            const { writable, readable } = new TextDecoderStream('utf-8', options);
            const writer = writable.getWriter();
            const chunks = outcome(collect(readable));
            for (let start = 0; start < bytes.length; start += size)
                writer.write(type(Uint8Array.from(bytes.slice(start, start + size)))).catch(() => {});
            writer.close().catch(() => {});
            return chunks.then((chunks) => Array.isArray(chunks) && chunks[0] !== 'rejected' ? chunks.join('') : chunks);
        };
        const text = 'a é € 😀', bytes = [0xef, 0xbb, 0xbf, ...new TextEncoder().encode(text)];
        const same = [];
        for (let size = 1; size <= bytes.length; size++)
            same.push(await decoded(bytes, size) === text,
                await decoded(bytes, size, { ignoreBOM: true }) === `﻿${text}`,
                await decoded(bytes, size, { fatal: true }) === text);
        log([same.length, same.every(Boolean)]);
        log([await decoded(bytes, 4, {}, (view) => view.buffer),
            await decoded(bytes, 4, {}, (view) => new DataView(view.buffer))]);
        // An unfinished character at the end, and bytes that are not UTF-8.
        const cut = [0x61, 0xf0, 0x9f, 0x98];
        log([await decoded(cut, 2), await decoded(cut, 2, { fatal: true }),
            await decoded([0x61, 0xff, 0x62], 1), await decoded([0x61, 0xff, 0x62], 1, { fatal: true })]
            .map((result) => result.replace(/^(TypeError).*/, '$1')));
        // Bytes that hold no whole character give no chunk.
        const held = new TextDecoderStream();
        const writer = held.writable.getWriter(), reader = held.readable.getReader();
        writer.write(new Uint8Array());
        writer.write(new Uint8Array([0xe2, 0x82]));
        writer.write(new Uint8Array([0xac]));
        log(await reader.read());
        for (const chunk of [undefined, null, 'text', 1, [1]]) {
            const stream = new TextDecoderStream(), reading = outcome(stream.readable.getReader().read());
            log([await outcome(stream.writable.getWriter().write(chunk)), await reading]
                .map((result) => result.split(':')[0]));
        }
        const named = new TextDecoderStream(' UTF8 ', { fatal: 1 });
        log([named.encoding, named.fatal, named.ignoreBOM, new TextDecoderStream().fatal]);
        ",
    )?;
    let mut expected = vec![
        json!([48, true]),
        json!(["a é € 😀", "a é € 😀"]),
        json!(["a\u{fffd}", "TypeError", "a\u{fffd}b", "TypeError"]),
        json!({"value": "€", "done": false}),
    ];
    expected.extend(vec![json!(["TypeError", "TypeError"]); 5]);
    expected.push(json!(["utf-8", true, false, false]));
    assert_eq!(logged, expected);
    Ok(())
}

#[test]
fn a_surrogate_pair_cut_in_two_is_encoded_whole() -> TestResult {
    let logged = piped(
        r"
        const encoded = async (...chunks) => {
            const stream = new TextEncoderStream(), writer = stream.writable.getWriter();
            for (const chunk of chunks) writer.write(chunk);
            writer.close();
            const parts = await collect(stream.readable);
            return parts.map((part) => [part instanceof Uint8Array, new TextDecoder().decode(part)]);
        };
        log([await encoded('a\ud83d', '\ude00b'), await encoded('\ud83d', '', '\ude00')]);
        // Halves without their other half.
        log([await encoded('\ud83d', 'a'), await encoded('\ud83d\ud83d', '\ude00'), await encoded('\ude00'),
            await encoded('a', '\ud83d')]);
        log([await encoded(''), await encoded(1, null, undefined, { toString: () => 'own' })]);
        const refused = new TextEncoderStream(), reading = outcome(refused.readable.getReader().read());
        log([await outcome(refused.writable.getWriter().write(Symbol())), await reading]
            .map((result) => result.split(':')[0]));
        log(new TextEncoderStream().encoding);
        ",
    )?;
    let parts = |texts: &[&str]| json!(texts.iter().map(|text| (true, text)).collect::<Vec<_>>());
    assert_eq!(
        logged,
        [
            json!([parts(&["a", "😀b"]), parts(&["😀"])]),
            json!([
                parts(&["\u{fffd}a"]),
                parts(&["\u{fffd}", "😀"]),
                parts(&["\u{fffd}"]),
                parts(&["a", "\u{fffd}"])
            ]),
            json!([[], parts(&["1", "null", "undefined", "own"])]),
            json!(["TypeError", "TypeError"]),
            json!("utf-8"),
        ]
    );
    Ok(())
}

#[test]
fn an_error_the_app_never_looks_at_is_no_unhandled_rejection() -> TestResult {
    // `logged` fails on an uncaught exception, so ending without one is the assertion.
    let logged = piped(
        r"
        const [stream, controller] = sink({});
        stream.getWriter().releaseLock();
        stream.getWriter();
        controller.error(new Error('unseen'));
        const [broken, breaker] = source();
        const { readable } = new TransformStream();
        broken.pipeThrough(new TextDecoderStream()).pipeThrough(new TransformStream());
        breaker.error(new Error('unseen'));
        readable.cancel(new Error('unseen'));
        await turns();
        log('quiet');
        ",
    )?;
    assert_eq!(logged, [json!("quiet")]);
    Ok(())
}

#[test]
fn a_long_chain_of_chunks_goes_through_in_order() -> TestResult {
    let logged = piped(
        r"
        const { writable, readable } = new TransformStream({}, undefined, { highWaterMark: Infinity });
        const writer = writable.getWriter();
        for (let chunk = 0; chunk < 10000; chunk++) writer.write(chunk);
        writer.close();
        let expected = 0;
        for await (const chunk of readable.pipeThrough(new TransformStream())) if (chunk === expected) expected++;
        log(expected);
        ",
    )?;
    assert_eq!(logged, [json!(10000)]);
    Ok(())
}

#[test]
fn transforms_loaded_after_a_bundle_patched_everything_still_work() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}{TRANSFORMS}{POISON}
        const out = {{ __proto__: null, unloaded: kinds(TRANSFORMS).join(), text: '', bytes: '', sink: '' }};
        const aborter = new AbortController(), {{ signal }} = aborter, {{ abort }} = AbortController.prototype;
        const euro = [new Uint8Array([0xe2]), new Uint8Array([0x82, 0xac]), new Uint8Array([0x21, 0xf0])];
        const StringPrototype = String.prototype, {{ concat }} = StringPrototype;
        poisonAll([String.prototype, AbortController, AbortController.prototype, AbortSignal,
            AbortSignal.prototype, EventTarget, EventTarget.prototype, Event, Event.prototype,
            TextEncoder, TextEncoder.prototype, TextDecoder, TextDecoder.prototype,
            Object.getPrototypeOf(Uint8Array.prototype), Uint8Array, ArrayBuffer, ArrayBuffer.prototype],
        ['promise', 'resolve', 'reject', 'error', 'reason', 'controller', 'settled', 'write', 'close',
            'abort', 'start', 'type', 'size', 'highWaterMark', 'transform', 'flush', 'cancel',
            'readableType', 'writableType', 'preventAbort', 'preventCancel', 'preventClose', 'signal',
            'fatal', 'ignoreBOM', 'stream', 'writer', 'reader', 'late', 'done'],
        ['AbortController', 'AbortSignal', 'EventTarget', 'Event', 'TextEncoder', 'TextDecoder',
            'Uint8Array', 'ArrayBuffer', 'String']);
        // The engine joins template literals with it, and the text globals in web.js have some.
        defineProperty(StringPrototype, 'concat', {{ __proto__: null, value: concat }});

        const open = () => {{
            let controller;
            const stream = new ReadableStream({{ __proto__: null, start(given) {{ controller = given; }},
                cancel(reason) {{ out.sink += '|cancel ' + reason; }} }});
            return {{ __proto__: null, stream, controller }};
        }};
        const settle = (promise, step) => {{
            apply(then, promise, [step, (error) => {{ out.sink += '|' + error; }}]);
        }};
        (async () => {{
            const bytes = open();
            for (let index = 0; index < euro.length; index++) bytes.controller.enqueue(euro[index]);
            bytes.controller.close();
            const shouting = new TransformStream({{ __proto__: null,
                transform(chunk, controller) {{ controller.enqueue(chunk + '-'); }},
                flush(controller) {{ controller.enqueue('end'); }} }},
                new CountQueuingStrategy({{ __proto__: null, highWaterMark: 2 }}));
            for await (const chunk of bytes.stream.pipeThrough(new TextDecoderStream()).pipeThrough(shouting))
                out.text += chunk;

            const encoder = new TextEncoderStream(), writer = encoder.writable.getWriter();
            void writer.write('\ud83d');
            void writer.write('\ude00');
            void writer.close();
            for await (const chunk of encoder.readable)
                for (let index = 0; index < 4; index++) out.bytes += chunk[index] + ' ';

            // An app that patches this breaks its own `await`, but no stream.
            poisonConstructor();
            const source = open();
            const sink = new WritableStream({{ __proto__: null, write(chunk) {{ out.sink += chunk; }},
                abort(reason) {{ out.sink += '|abort ' + reason; }} }});
            settle(source.stream.pipeTo(sink, {{ __proto__: null, signal }}), () => {{ out.sink += '|never'; }});
            source.controller.enqueue(1);
            source.controller.enqueue(2);
            later(() => apply(abort, aborter, ['stop']));
            later(() => write(stringify(out)), 1);
        }})();
        ",
    ))?;
    let unloaded = ["accessor"; 9].join(",");
    assert_eq!(
        logged,
        [json!({
            "unloaded": unloaded,
            "text": "€-!-\u{fffd}-end",
            "bytes": "240 159 152 128 ",
            "sink": "12|abort stop|cancel stop|stop",
        })]
    );
    Ok(())
}
