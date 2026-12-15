//! `Blob` and `File` as `web/blob.js` defines them, run as whole bundles on the virtual
//! clock. The expected values are the File API's, apart from the differences that the file
//! itself names.

use super::web_globals::{GET, global, logged, shapes, tag};
use super::web_streams::{KINDS, POISON, heap_after};
use super::*;
use serde_json::{Value as Json, json};

/// `kinds(BLOBS)` is how the three globals of the file are defined now; see [`KINDS`].
const BLOBS: &str = "const BLOBS = ['Blob', 'File', 'FormData'];";

/// Runs the async function body `body` after [`KINDS`], [`BLOBS`] and these helpers, and
/// returns what it logged:
///
/// - `outcome(promise)` resolves to what it settled with, an error as `"<name>: <message>"`;
/// - `bytesOf(blob)` resolves to its bytes in a plain array.
fn blobbed(body: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    logged(&format!(
        r"{KINDS}{BLOBS}
        const outcome = (promise) => promise.then((value) => value,
            (error) => `${{error.name}}: ${{error.message}}`);
        const bytesOf = async (blob) => [...await blob.bytes()];
        (async () => {{ {body} }})().catch((error) => log(['failed', String(error), error.stack]));"
    ))
}

#[test]
fn blob_and_file_have_the_standard_shape() -> TestResult {
    // The comma expression reads one first, which loads the file.
    let shapes = shapes("(Blob, ['Blob', 'File'])")?;
    assert_eq!(
        shapes,
        json!({
            "Blob": {
                "property": global(), "name": "Blob", "length": 0, "tag": tag("Blob"),
                "members": {
                    "size": GET, "type": GET, "slice": 0, "stream": 0, "text": 0,
                    "arrayBuffer": 0, "bytes": 0,
                },
                "statics": {}, "enumerable": [],
            },
            "File": {
                "property": global(), "name": "File", "length": 2, "tag": tag("File"),
                "members": {"name": GET, "lastModified": GET}, "statics": {}, "enumerable": [],
            },
        })
    );
    let logged = blobbed(
        r"
        const file = new File([], 'a');
        log([file instanceof File, file instanceof Blob, Object.getPrototypeOf(File) === Blob,
            String(file), String(new Blob()), Reflect.ownKeys(file)]);
        const { size, type } = Object.getOwnPropertyDescriptors(Blob.prototype);
        const { name } = Object.getOwnPropertyDescriptors(File.prototype);
        log([() => Blob(), () => File([], 'a'), () => size.get.call({}), () => type.get.call(1),
            () => name.get.call(new Blob()), () => Blob.prototype.slice.call({}),
            () => Blob.prototype.stream.call(Object.create(file)),
        ].map((attempt) => thrown(attempt).split(':')[0]));
        // A method that gives a promise rejects it and does not throw.
        const rejected = [];
        for (const method of ['text', 'arrayBuffer', 'bytes'])
            rejected.push((await outcome(Blob.prototype[method].call({}))).split(':')[0]);
        log(rejected);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([true, true, true, "[object File]", "[object Blob]", []]),
            json!(vec!["TypeError"; 7]),
            json!(vec!["TypeError"; 3]),
        ]
    );
    Ok(())
}

#[test]
fn reading_one_of_the_three_globals_replaces_all_and_a_mock_of_one_wins() -> TestResult {
    let logged = blobbed(
        r"
        log([kinds(BLOBS), BLOBS.every((name) => name in globalThis),
            Object.keys(globalThis).some((name) => BLOBS.includes(name))]);
        log([File.name, kinds(BLOBS), kinds(), kinds(['crypto'])]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([["accessor", "accessor", "accessor"], true, false]),
            json!([
                "File",
                ["data", "data", "data"],
                ["accessor", "accessor", "accessor"],
                ["accessor"]
            ]),
        ]
    );
    for replace in [
        "globalThis.FormData = Mock;",
        "FormData = Mock;",
        "Object.defineProperty(globalThis, 'FormData', { value: Mock, writable: true, configurable: true });",
        "var FormData = Mock;",
    ] {
        let logged = self::logged(&format!(
            r"{KINDS}{BLOBS}
            class Mock {{}}
            {replace}
            log([new FormData() instanceof Mock, kinds(BLOBS)]);
            log([new Blob().size, FormData === Mock, kinds(BLOBS)]);"
        ))?;
        assert_eq!(
            logged,
            [
                json!([true, ["accessor", "accessor", "data"]]),
                json!([0, true, ["data", "data", "data"]]),
            ],
            "{replace}"
        );
    }
    // A name the bundle replaced is told by its own property, whatever it inherits.
    let logged = self::logged(
        r"
        globalThis.FormData = 'mine';
        let asked = 0;
        Object.defineProperty(Object.prototype, 'get', { get() { asked++; }, configurable: true });
        const { size } = new Blob(['x']);
        delete Object.prototype.get;
        log([size, FormData, asked]);
        ",
    )?;
    assert_eq!(logged, [json!([1, "mine", 0])]);
    Ok(())
}

#[test]
fn every_kind_of_part_gives_its_bytes_in_order() -> TestResult {
    let logged = blobbed(
        r"
        const buffer = new Uint8Array([1, 2, 3, 4, 5]).buffer;
        const detached = new ArrayBuffer(4), view = new Uint8Array(detached), data = new DataView(detached);
        detached.transfer();
        const resizable = new ArrayBuffer(4, { maxByteLength: 8 });
        const short = new Uint8Array(resizable, 2, 2), shortData = new DataView(resizable, 2, 2);
        resizable.resize(3);
        const read = async (...parts) => bytesOf(new Blob(parts));
        log(await read('hé', '\ud800', new String('s')));
        log(await read(buffer, new Uint8Array(buffer, 1, 2), new Uint16Array([258]), new DataView(buffer, 3, 1)));
        log(await read(new Blob(['ab']), new File(['c'], 'n'), new Blob(['abcdef']).slice(3, 5)));
        log(await read(detached, view, data, short, shortData, resizable));
        const texts = [1, null, undefined, true, [2, 3], { toString: () => 'own' }, () => {}, 5n];
        log(await new Blob(texts).text());
        // Anything iterable gives the parts.
        log([await new Blob(new Set(['x', 'y'])).text(), await new Blob((function* () { yield 1; yield 2; })()).text(),
            await new Blob(new String('abc')).text(), await new Blob(new Uint8Array([7, 8])).text(),
            await new Blob([]).text(), await new Blob(undefined).text()]);
        const refused = [null, 1, 'text', {}, new Blob(['x']), new ArrayBuffer(1), () => {}];
        log(refused.map((parts) => thrown(() => new Blob(parts))));
        log([[Symbol()], [new SharedArrayBuffer(1)], [new Uint8Array(new SharedArrayBuffer(1))]]
            .map((parts) => thrown(() => new Blob(parts))));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([104, 195, 169, 239, 191, 189, 115]),
            json!([1, 2, 3, 4, 5, 2, 3, 2, 1, 4]),
            json!([97, 98, 99, 100, 101]),
            json!([0, 0, 0]),
            json!("1nullundefinedtrue2,3own() => {}5"),
            json!(["xy", "12", "abc", "78", "", ""]),
            json!(vec!["TypeError: The parts must be an iterable object"; 7]),
            json!([
                "TypeError: cannot convert symbol to string",
                "TypeError: A SharedArrayBuffer cannot be part of a Blob",
                "TypeError: A SharedArrayBuffer cannot be part of a Blob"
            ]),
        ]
    );
    Ok(())
}

#[test]
fn arguments_are_converted_in_the_order_of_web_idl_before_any_byte_is_read() -> TestResult {
    let logged = blobbed(
        r"
        const asked = [];
        const tell = (name, value) => ({ toString() { asked.push(name); return value; } });
        const options = (names) => new Proxy({}, { get(_, name) { asked.push(`get ${name}`); return names[name]; } });
        new Blob([tell('one', '1'), tell('two', '2')],
            options({ type: tell('type', 't'), endings: tell('endings', 'native') }));
        new File([tell('part', '')], tell('name', 'n'), options({ lastModified: { valueOf() { asked.push('time'); return 1; } } }));
        log(asked);

        // What a later conversion does to a buffer counts, and a list it changes does not.
        const bytes = new Uint8Array([1, 2]), gone = new ArrayBuffer(3), parts = [bytes, gone];
        parts.push({ toString() { bytes[0] = 9; gone.transfer(); return ''; } });
        log(await bytesOf(new Blob(parts, { get type() { bytes[1] = 8; parts.length = 0; return ''; } })));

        const broken = [() => new Blob([], 1), () => new Blob([], { endings: 'lf' }),
            () => new Blob([{ toString() { throw new RangeError('mine'); } }]),
            () => new Blob({ [Symbol.iterator]() { return { next() { throw new RangeError('next'); } }; } }),
            () => new File(), () => new File([]), () => new File(undefined, 'n'), () => new File([], Symbol()),
            () => new File([], 'n', 'x'), () => new File([], 'n', { lastModified: 1n })];
        log(broken.map(thrown));
        // An iterator is closed when a part of it is refused.
        let closed = 0;
        const closing = { [Symbol.iterator]: () => ({ next: () => ({ done: false, value: Symbol() }),
            return() { closed++; return {}; } }) };
        log([thrown(() => new Blob(closing)), closed]);
        // The method that gives the iterator is read once.
        let reads = 0;
        const given = { get [Symbol.iterator]() { reads++; return function () { return ['x'].values(); }; } };
        log([await new Blob(given).text(), reads, thrown(() => new Blob({ [Symbol.iterator]: 1 })).split(':')[0]]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "one",
                "two",
                "get endings",
                "endings",
                "get type",
                "type",
                "part",
                "name",
                "get endings",
                "get type",
                "get lastModified",
                "time"
            ]),
            json!([9, 8]),
            json!([
                "TypeError: options must be an object",
                "TypeError: endings must be \"transparent\" or \"native\"",
                "RangeError: mine",
                "RangeError: next",
                "TypeError: File requires 2 arguments, but only 0 present",
                "TypeError: File requires 2 arguments, but only 1 present",
                "TypeError: The parts must be an iterable object",
                "TypeError: cannot convert symbol to string",
                "TypeError: options must be an object",
                "TypeError: bigint argument with unary +"
            ]),
            json!(["TypeError: cannot convert symbol to string", 1]),
            json!(["x", 1, "TypeError"]),
        ]
    );
    Ok(())
}

#[test]
fn a_type_is_lower_case_printable_ascii_and_endings_change_strings_only() -> TestResult {
    let logged = blobbed(
        r"
        const types = ['Text/PLAIN; Charset=UTF-8', '', 'a\nb: c', 'a\rb', 'a\u0000', '\u007f', 'café',
            '\u212a', ' ~', null, 5];
        log(types.map((type) => new Blob([], { type }).type));
        log([new Blob([], { type: undefined }).type, new Blob([], null).type, new Blob(['x']).slice(0, 1, 'A/B\n').type,
            new Blob(['x']).slice(0, 1, 'A/B').type, new File([], 'n', { type: 'A/B' }).type]);
        const text = 'a\r\nb\rc\nd\r\r\n\n\r';
        const whole = async (parts, endings) => new Blob(parts, { endings }).text();
        log([await whole([text], 'native'), await whole([text], 'transparent') === text, await whole([text]) === text]);
        // Each string is converted by itself, and bytes are left alone.
        log([await whole(['a\r', '\nb'], 'native'), await whole([new Blob(['\r\n']), new TextEncoder().encode('\r')], 'native')]);
        log(await bytesOf(new Blob(['čĊ\r\n'], { endings: 'native' })));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "text/plain; charset=utf-8",
                "",
                "",
                "",
                "",
                "",
                "",
                "",
                " ~",
                "null",
                "5"
            ]),
            json!(["", "", "", "a/b", "a/b"]),
            json!(["a\nb\nc\nd\n\n\n\n", true, true]),
            json!(["a\n\nb", "\r\n\r"]),
            json!([196, 141, 196, 138, 10]),
        ]
    );
    Ok(())
}

#[test]
fn slice_clamps_its_range_as_web_idl_does() -> TestResult {
    let logged = blobbed(
        r"
        const blob = new Blob(['0123456789'], { type: 'a/b' });
        const ranges = [[], [3], [3, 6], [-4], [-4, -1], [6, 3], [0, 99], [99], [-99, 2], [undefined, 4], [null, null],
            [1.5, 2.5], [2.5, 3.5], [-1.5], [-2.5], [0.5, 1.5], [-0.5], [NaN, 3], ['2', '4'], [2 ** 53, 2 ** 64],
            [-Infinity, Infinity], [Infinity], [-(2 ** 63), 1], [0, -10], [0, -11]];
        const texts = [];
        for (const range of ranges) texts.push(await blob.slice(...range).text());
        log(texts);
        const inner = blob.slice(2, 8).slice(1, -1);
        log([await inner.text(), inner.size, inner.type, await inner.slice(-2).text()]);
        const order = [];
        const tell = (name, value) => ({ valueOf() { order.push(name); return value; }, toString() { order.push(name); return value; } });
        log([await blob.slice(tell('start', 1), tell('end', 3), tell('type', 'T')).text(), order,
            thrown(() => blob.slice(1n)), thrown(() => blob.slice(Symbol()))]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "0123456789",
                "3456789",
                "345",
                "6789",
                "678",
                "",
                "0123456789",
                "",
                "01",
                "0123",
                "",
                "",
                "23",
                "89",
                "89",
                "01",
                "0123456789",
                "012",
                "23",
                "",
                "0123456789",
                "",
                "0",
                "",
                ""
            ]),
            json!(["3456", 4, "", "56"]),
            json!([
                "12",
                ["start", "end", "type"],
                "TypeError: bigint argument with unary +",
                "TypeError: cannot convert symbol to number"
            ]),
        ]
    );
    Ok(())
}

#[test]
fn no_buffer_an_app_holds_reaches_the_bytes_of_a_blob() -> TestResult {
    let logged = blobbed(
        r"
        const source = new Uint8Array([1, 2, 3]), blob = new Blob([source]);
        const file = new File([blob], 'n'), part = blob.slice(1), clone = structuredClone(blob);
        source.fill(0);
        source.buffer.transfer();
        (await blob.bytes()).fill(0);
        new Uint8Array(await blob.arrayBuffer()).fill(0);
        for await (const chunk of blob.stream()) { chunk.fill(0); chunk.buffer.transfer(); }
        new Uint8Array(await new Response(blob).arrayBuffer()).fill(0);
        (await new Request('https://a/', { method: 'POST', body: blob }).bytes()).fill(0);
        for await (const chunk of new Response(blob).body) chunk.fill(0);
        const buffer = await blob.arrayBuffer(), bytes = await part.bytes();
        log([await bytesOf(blob), await bytesOf(file), await bytesOf(part), await bytesOf(clone),
            buffer.byteLength, bytes.byteOffset, bytes.buffer.byteLength]);
        // And what a response gave as a Blob is no one else's either.
        const given = new Uint8Array([4, 5]), response = new Response(given), read = await response.blob();
        given.fill(0);
        log(await bytesOf(read));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([[1, 2, 3], [1, 2, 3], [2, 3], [1, 2, 3], 3, 0, 2]),
            json!([4, 5])
        ]
    );
    Ok(())
}

#[test]
fn slices_files_and_clones_share_the_bytes_of_their_blob() -> TestResult {
    // Copies of 4 MiB each would be 40 GB here, far over the heap limit of a session.
    let logged = blobbed(
        r"
        const size = 4 * 1024 * 1024, blob = new Blob([new Uint8Array(size)]), kept = [];
        let last = blob;
        for (let index = 0; index < 10000; index++) {
            kept.push(blob.slice(index % 7));
            last = last.slice(1);
        }
        for (let index = 0; index < 1000; index++)
            kept.push(new File([blob], 'n'), new Blob([blob]), structuredClone(blob));
        log([kept.length, last.size === size - 10000, kept.every((part) => part.size > size - 7)]);
        ",
    )?;
    assert_eq!(logged, [json!([13_000, true, true])]);
    Ok(())
}

#[test]
fn a_blob_is_read_as_text_bytes_a_buffer_and_a_stream() -> TestResult {
    let logged = blobbed(
        r"
        const blob = new Blob([new Uint8Array([0xef, 0xbb, 0xbf, 0x68, 0xff])]);
        log([await blob.text(), await bytesOf(blob), (await blob.bytes()) instanceof Uint8Array,
            (await blob.arrayBuffer()) instanceof ArrayBuffer, await blob.text()]);
        const size = 150000, bytes = new Uint8Array(size).map((_, index) => index % 251);
        const lengths = [];
        let at = 0, equal = true;
        for await (const chunk of new Blob([bytes]).slice(1).stream()) {
            lengths.push(chunk.length);
            for (const byte of chunk) equal &&= byte === bytes[++at];
        }
        log([lengths, equal]);
        const empty = new Blob().stream();
        log([empty instanceof ReadableStream, await empty.getReader().read()]);
        const reader = blob.stream().getReader();
        const first = await reader.read();
        log([[...first.value], (await reader.read()).done, (await blob.stream().cancel('r')) === undefined]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "h\u{fffd}",
                [0xef, 0xbb, 0xbf, 0x68, 0xff],
                true,
                true,
                "h\u{fffd}"
            ]),
            json!([[65_536, 65_536, 18_927], true]),
            json!([true, {"done": true}]),
            json!([[0xef, 0xbb, 0xbf, 0x68, 0xff], true, true]),
        ]
    );
    Ok(())
}

#[test]
fn a_file_has_a_name_and_a_time_and_its_slice_is_a_plain_blob() -> TestResult {
    let logged = blobbed(
        r"
        const file = new File(['abc'], 'a/b\ud800.txt', { type: 'Text/Plain', lastModified: 12.9 });
        log([file.name, file.lastModified, file.type, file.size, await file.text()]);
        const times = [0, -5.5, NaN, null, true, '7', new Date(3), Infinity];
        log(times.map((lastModified) => new File([], 'n', { lastModified }).lastModified));
        const before = Date.now(), now = new File([], 'n').lastModified;
        log([now >= before && now <= Date.now(), new File([], null).name]);
        const part = file.slice(1, 2);
        log([part instanceof File, part.constructor === Blob, await part.text(), part.type]);
        class Named extends File { get shout() { return this.name.toUpperCase(); } }
        const named = new Named(['x'], 'n');
        log([named.shout, named instanceof Named, named.slice() instanceof File, await named.text()]);
        // None of the members can be written.
        const write = (key) => thrown(() => { 'use strict'; file[key] = 1; }).split(':')[0];
        log(['name', 'lastModified', 'size', 'type'].map(write));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["a/b\u{fffd}.txt", 12, "text/plain", 3, "abc"]),
            json!([0, -5, 0, 0, 1, 7, 3, 0]),
            json!([true, "null"]),
            json!([false, true, "b", ""]),
            json!(["N", true, false, "x"]),
            json!(vec!["TypeError"; 4]),
        ]
    );
    Ok(())
}

#[test]
fn a_blob_over_a_limit_is_refused_before_its_bytes_are_joined() -> TestResult {
    let logged = blobbed(
        r"
        // 2 GiB of parts that share 32 MiB.
        const part = new Blob([new ArrayBuffer(32 * 1024 * 1024)]);
        log(thrown(() => new Blob(Array(64).fill(part))));
        log([thrown(() => new Blob(['x'.repeat(16 * 1024 * 1024 + 1)])), (await outcome(part.text())).split(':')[0], part.size]);
        ",
    )?;
    assert_eq!(
        logged[0],
        json!("RangeError: A Blob holds at most 2147483647 bytes")
    );
    assert!(
        logged[1][0]
            .as_str()
            .is_some_and(|text| text.starts_with("RangeError: ")),
        "{}",
        logged[1]
    );
    assert_eq!(logged[1][1], json!("RangeError"));
    assert_eq!(logged[1][2], json!(32 * 1024 * 1024));
    Ok(())
}

#[test]
fn many_parts_and_a_long_chain_of_blobs_cost_linear_work() -> TestResult {
    let logged = blobbed(
        r"
        const parts = [];
        for (let index = 0; index < 100000; index++) parts.push(index % 3 === 0 ? 'ab' : index % 3 === 1 ? new Uint8Array(1) : new Blob(['c']));
        const blob = new Blob(parts);
        let nested = new Blob(['x']);
        for (let index = 0; index < 100000; index++) nested = new Blob([nested]);
        let text = new Blob(['\r\n'.repeat(1000000)], { endings: 'native' });
        log([blob.size, await nested.text(), text.size]);
        ",
    )?;
    assert_eq!(logged, [json!([133_334, "x", 1_000_000])]);
    Ok(())
}

#[test]
fn blobs_loaded_after_a_bundle_patched_everything_still_work() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}{BLOBS}{POISON}
        const out = {{ __proto__: null, unloaded: kinds(BLOBS).join(), text: '' }};
        const typed = Object.getPrototypeOf(Uint8Array.prototype), {{ iterator }} = Symbol;
        const bytes = new Uint8Array([65, 66, 67]), {{ buffer }} = bytes, data = new DataView(buffer, 1, 1);
        const list = {{ __proto__: null, [iterator]: () => {{
            const parts = ['a\r\n', bytes, data, buffer, 5];
            let at = 0;
            return {{ __proto__: null, next: () => ({{ __proto__: null, done: at === 5, value: parts[at++] }}) }};
        }} }};
        const options = {{ __proto__: null, type: 'A/B', endings: 'native', lastModified: 3 }};
        const decoder = new TextDecoder(), {{ decode }} = TextDecoder.prototype;
        poisonAll([String.prototype, String, Date, typed, Object.getPrototypeOf(Uint8Array), Uint8Array, Uint8Array.prototype,
            ArrayBuffer, ArrayBuffer.prototype, DataView, DataView.prototype, SharedArrayBuffer.prototype,
            TextEncoder.prototype, TextDecoder.prototype],
            ['value', 'get', 'set', 'writable', 'enumerable', 'configurable', 'native', 'type', 'endings', 'size',
            'name', 'pull', 'cancel', 'start', '0', '1', '2'],
            ['Uint8Array', 'ArrayBuffer', 'DataView', 'TextEncoder', 'TextDecoder', 'String', 'Date', 'Math',
            'ReadableStream', 'SharedArrayBuffer']);
        // So that `then` below does not ask the poisoned `Promise` for its species.
        poisonConstructor();
        const settle = (promise, step) => apply(then, promise, [step, (error) => {{ out.text += ` failed ${{error}}`; }}]);
        const file = new File(list, 'n', options), BlobType = Blob;
        const part = file.slice(-7, 4, 'C'), one = new BlobType({{ __proto__: null, [iterator]: () => {{
            let left = 1;
            return {{ __proto__: null, next: () => ({{ __proto__: null, done: left-- === 0, value: file }}) }};
        }} }});
        out.members = file.name + file.type + file.size + file.lastModified + part.type + part.size + one.size;
        settle(file.text(), (text) => {{ out.text += text + '|'; }});
        settle(part.bytes(), (read) => {{ out.text += read[0] + '|'; }});
        settle(one.arrayBuffer(), (buffer) => {{ out.text += (buffer !== undefined) + '|'; }});
        settle(part.stream().getReader().read(), (read) => {{ out.text += read.value[0] + '|'; }});
        try {{ new BlobType(5); }} catch (error) {{ out.refused = error instanceof SavedTypeError; }}
        later(() => write(stringify(out)));"
    ))?;
    assert_eq!(
        logged,
        [json!({
            "unloaded": "accessor,accessor,accessor",
            // "a", LF, "ABC", "B", "ABC", "5": ten bytes.
            "members": "na/b103c110",
            "text": "a\nABCBABC5|66|true|66|",
            "refused": true,
        })]
    );
    Ok(())
}

#[test]
fn running_out_of_stack_never_changes_what_a_blob_holds() -> TestResult {
    // Telling a buffer from an object to stringify is a call that throws, so one that throws
    // for want of stack must not pass for a "no".
    let logged = logged(
        r"
        const buffer = new ArrayBuffer(3), view = new DataView(buffer), inner = new Blob([buffer]);
        const errors = new Set();
        let wrong = 0, right = 0;
        new Blob();
        const dive = () => {
            try { dive(); } catch (_) {}
            if (right > 200) return;
            for (const part of [buffer, view, inner])
                try { if (new Blob([part, 'x']).size === 4) right++; else wrong++; }
                catch (error) { errors.add(error.name); }
        };
        dive();
        log([right > 200, wrong, [...errors]]);
        ",
    )?;
    assert_eq!(logged, [json!([true, 0, ["RangeError"]])]);
    Ok(())
}

#[test]
fn a_blob_and_a_test_for_one_load_no_stream_and_no_random_source() {
    let unused = heap_after("");
    let asked = heap_after("({}) instanceof FormData; globalThis.Blob;");
    let used = heap_after("new Blob(['x'], { type: 'a/b' }).text().then(() => {});");
    let sent = heap_after("new Response(new FormData()).text().then(() => {});");
    let readable = heap_after("ReadableStream;");
    let streamed = heap_after("new Blob(['x']).stream();");
    assert!(asked > unused, "{unused} -> {asked}");
    assert!(asked < readable, "{asked} is not under {readable}");
    assert!(used - asked < 4_000, "{asked} -> {used}");
    // Only a form that is sent needs multipart.js and the random bytes of its boundary.
    assert!(sent - asked > 4_000, "{asked} -> {sent}");
    assert!(streamed > readable, "{readable} -> {streamed}");
}
