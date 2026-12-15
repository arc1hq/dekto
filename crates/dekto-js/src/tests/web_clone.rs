//! `structuredClone` as `web/clone.js` defines it, run as whole bundles on the virtual
//! clock. The expected values are the HTML standard's, apart from the differences that the
//! file itself names.

use super::web_globals::{bundle, logged, read};
use super::web_streams::{KINDS, POISON, heap_after};
use super::*;
use serde_json::json;

/// `type(value)` names a value's own built-in type, whatever its prototype or tag says, and
/// `refusal(value, options)` is how `structuredClone` refuses it, or `"returned"`.
const TYPE: &str = r"
    const type = (value) => {
        const tests = { Map: () => Map.prototype.has.call(value), Set: () => Set.prototype.has.call(value),
            Date: () => Date.prototype.getTime.call(value), RegExp: () => RegExp.prototype.exec.call(value, '') };
        for (const name in tests) try { tests[name](); return name; } catch (_) {}
        return 'Object';
    };
    const refusal = (value, options) => {
        try { structuredClone(value, options); return 'returned'; }
        catch (error) { return error instanceof DOMException ? `${error.name} ${error.code}` : `threw ${error}`; }
    };
";

/// What [`TYPE`]'s `refusal` gives for a value that cannot be cloned.
const REFUSED: &str = "DataCloneError 25";

#[test]
fn structured_clone_is_a_plain_function_once_read_and_a_mock_wins() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}
        const CLONE = ['structuredClone'];
        log([kinds(CLONE), 'structuredClone' in globalThis, Object.keys(globalThis).includes('structuredClone')]);
        log([structuredClone.name, structuredClone.length, 'prototype' in structuredClone,
            Object.getOwnPropertyDescriptor(globalThis, 'structuredClone').enumerable, kinds(CLONE), kinds()]);
        structuredClone = 'mocked';
        log(structuredClone);"
    ))?;
    assert_eq!(
        logged,
        [
            json!([["accessor"], true, false]),
            json!([
                "structuredClone",
                1,
                false,
                false,
                ["data"],
                ["accessor", "accessor", "accessor"]
            ]),
            json!("mocked"),
        ]
    );
    let unread = self::logged(&format!(
        "{KINDS} globalThis.structuredClone = () => 'mocked';
        log([structuredClone(1), kinds(['structuredClone'])]);"
    ))?;
    assert_eq!(unread, [json!(["mocked", ["data"]])]);
    Ok(())
}

#[test]
fn plain_data_is_copied_with_its_types() -> TestResult {
    let logged = logged(
        r"
        const same = (value) => Object.is(structuredClone(value), value);
        log([undefined, null, true, 0, -0, NaN, 1.5, 12n, '', 'hé\ud800'].map(same));

        class Point { #hidden = 1; constructor() { this.x = 1; } get y() { return 2; } }
        const source = { nested: { list: [1, 'two', null, undefined] }, __proto__: { inherited: 1 } };
        Object.defineProperty(source, 'hidden', { value: 1 });
        source[Symbol('key')] = 1;
        const copy = structuredClone(source), point = structuredClone(new Point());
        log([copy, copy !== source, copy.nested.list !== source.nested.list, Reflect.ownKeys(copy).length,
            copy.nested.list.length, Object.getPrototypeOf(copy) === Object.prototype, 'inherited' in copy,
            point, Object.getPrototypeOf(point) === Object.prototype]);
        log(Object.getOwnPropertyDescriptor(structuredClone(Object.freeze({ a: 1 })), 'a'));
        // An own property by this name is data like any other.
        const named = structuredClone(JSON.parse('{\'__proto__\': {\'a\': 1}}'.replaceAll('\'', '\x22')));
        log([Object.keys(named), Object.getPrototypeOf(named) === Object.prototype]);

        const boxed = [new Boolean(false), new Number(-0), new String('text'), Object(5n)].map((value) => {
            value.extra = 1;
            const copy = structuredClone(value);
            return [typeof copy, copy !== value, Object.is(copy.valueOf(), value.valueOf()), 'extra' in copy];
        });
        log([...new Set(boxed.map(String))]);
        const date = structuredClone(new Date(5)), invalid = structuredClone(new Date(NaN));
        log([date instanceof Date, date.getTime(), invalid instanceof Date, Number.isNaN(invalid.getTime())]);
        const pattern = /a\/b/dgimsuy;
        pattern.lastIndex = 3;
        pattern.exec = null;
        const regexp = structuredClone(pattern);
        log([String(regexp), regexp.lastIndex, Object.hasOwn(regexp, 'exec'), structuredClone(/[a&&b]/v).flags]);

        const key = { key: 1 };
        const map = structuredClone(new Map([[key, new Set([1, key])], ['b', -0], [NaN, 2]]));
        const [first, second] = [...map.keys()];
        log([map instanceof Map, first !== key, first, [...map.get(first)][1] === first, second, map.get(NaN), map.size]);
        ",
    )?;
    let descriptor =
        json!({"value": 1, "writable": true, "enumerable": true, "configurable": true});
    assert_eq!(
        logged,
        [
            json!(vec![true; 10]),
            json!([
                {"nested": {"list": [1, "two", null, null]}},
                true, true, 1, 4, true, false, {"x": 1}, true
            ]),
            descriptor,
            json!([["__proto__"], true]),
            json!(["object,true,true,false"]),
            json!([true, 5, true, true]),
            json!(["/a\\/b/dgimsuy", 0, false, "v"]),
            json!([true, true, {"key": 1}, true, "b", 2, 3]),
        ]
    );
    Ok(())
}

#[test]
fn cycles_and_shared_references_keep_their_shape() -> TestResult {
    let logged = logged(
        r"
        const shared = new Date(1), root = { left: shared, right: [shared] };
        root.self = root;
        root.map = new Map([[root, root]]);
        root.set = new Set([root.map]);
        root.error = new Error('looped', { cause: root });
        root.boxed = [Object(1)];
        root.boxed.push(root.boxed[0]);
        const copy = structuredClone(root);
        log([copy !== root, copy.self === copy, copy.map.get(copy) === copy, copy.map.size, copy.set.has(copy.map),
            copy.error.cause === copy, copy.left === copy.right[0], copy.left !== shared,
            copy.boxed[0] === copy.boxed[1]]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([true, true, true, 1, true, true, true, true, true])]
    );
    Ok(())
}

#[test]
fn a_value_nested_100_000_deep_is_cloned() -> TestResult {
    let logged = logged(
        r"
        const DEPTH = 100000;
        const levels = {
            array: [(inner) => [inner], (value) => value[0]],
            object: [(inner) => ({ inner }), (value) => value.inner],
            key: [(inner) => new Map([[inner, 1]]), (value) => value.keys().next().value],
            value: [(inner) => new Map([[1, inner]]), (value) => value.get(1)],
            set: [(inner) => new Set([inner]), (value) => value.values().next().value],
            cause: [(inner) => new Error('', { cause: inner }), (value) => value.cause],
        };
        for (const name in levels) {
            const [wrap, unwrap] = levels[name];
            let value = 'end', depth = 0;
            for (let level = 0; level < DEPTH; level++) value = wrap(value);
            for (value = structuredClone(value); value !== 'end'; value = unwrap(value)) depth++;
            log([name, depth]);
        }
        // What cannot be cloned at the bottom is reported, not lost.
        let value = () => {};
        for (let level = 0; level < DEPTH; level++) value = [value];
        log(thrown(() => structuredClone(value)));
        ",
    )?;
    let deep = |name: &str| json!([name, 100_000]);
    assert_eq!(
        logged,
        [
            deep("array"),
            deep("object"),
            deep("key"),
            deep("value"),
            deep("set"),
            deep("cause"),
            json!("DataCloneError: A function cannot be cloned"),
        ]
    );
    Ok(())
}

#[test]
fn getters_run_once_in_order_and_may_change_what_comes_next() -> TestResult {
    let logged = logged(
        r"
        const ran = [];
        const copy = structuredClone({
            get a() { ran.push('a'); return { get inner() { ran.push('a.inner'); return 1; } }; },
            get b() { ran.push('b'); return [{ get item() { ran.push('b[0].item'); return 2; } }, ran.push('b[1]')]; },
            get c() { ran.push('c'); return ran.length; },
        });
        log([ran, copy, Object.getOwnPropertyDescriptor(copy, 'c').value]);

        // What is gone is skipped, what is new is not looked at and what changed is read late.
        log(structuredClone({ get a() { delete this.b; this.c = 'late'; this.d = 1; return 1; }, b: 2, c: 3 }));
        const shrinking = [{ get x() { shrinking.length = 1; return 1; } }, 2, 3];
        const growing = [{ get x() { growing.push(3); return 1; } }, 2];
        const filling = [{ get x() { filling[1] = 1; return 1; } }, , 2];
        for (const list of [shrinking, growing, filling]) {
            const copy = structuredClone(list);
            log([copy.length, Object.keys(copy)]);
        }

        let caught;
        const thrower = { before: 1, get bad() { throw { mine: true }; }, get after() { ran.push('after'); } };
        try { structuredClone([thrower]); } catch (error) { caught = error; }
        log([caught, ran.includes('after'), structuredClone({ fine: 1 })]);

        // A getter may clone as well.
        log(structuredClone({ get text() { return structuredClone([new String('inner')]); }, other: [new String('outer')] }));
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                ["a", "a.inner", "b", "b[1]", "b[0].item", "c"],
                {"a": {"inner": 1}, "b": [{"item": 2}, 4], "c": 6},
                6
            ]),
            json!({"a": 1, "c": "late"}),
            json!([3, ["0"]]),
            json!([2, ["0", "1"]]),
            json!([3, ["0", "2"]]),
            json!([{"mine": true}, false, {"fine": 1}]),
            json!({"text": ["inner"], "other": ["outer"]}),
        ]
    );
    Ok(())
}

#[test]
fn a_map_or_set_is_cloned_as_it_was_when_it_was_met() -> TestResult {
    let logged = logged(
        r"
        const map = new Map(), set = new Set();
        map.set({ get x() { map.clear(); map.set('new', 1); return 1; } }, 'value').set(2, 3);
        set.add({ get x() { set.clear(); set.add('new'); return 1; } }).add(2);
        log([[...structuredClone(map)], [...map], [...structuredClone(set)], [...set]]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            [[{"x": 1}, "value"], [2, 3]],
            [["new", 1]],
            [{"x": 1}, 2],
            ["new"]
        ])]
    );
    Ok(())
}

#[test]
fn arrays_keep_holes_and_extra_properties_and_cost_only_what_they_hold() -> TestResult {
    let logged = logged(
        r"
        const list = [1, , 3, undefined];
        list.length = 6;
        list.name = 'extra';
        list['01'] = 'no index';
        Object.defineProperty(list, 'hidden', { value: 1 });
        const copy = structuredClone(list);
        log([copy.length, Object.keys(copy), copy.name, 'hidden' in copy, Array.isArray(copy)]);

        // A loop over the length would not end before the watchdog.
        const sparse = ['first'];
        sparse[4294967290] = { last: true };
        sparse.length = 4294967295;
        const cloned = structuredClone(sparse);
        log([cloned.length, Object.keys(cloned), cloned[4294967290], structuredClone(new Array(4294967295)).length]);

        // What an array inherits is not its own, hole or not.
        Array.prototype[1] = 'inherited';
        Array.prototype.more = 'inherited';
        const holes = structuredClone([1, , 3]);
        delete Array.prototype[1];
        delete Array.prototype.more;
        log([holes.length, Object.keys(holes)]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([6, ["0", "2", "3", "name", "01"], "extra", false, true]),
            json!([
                4_294_967_295_u32,
                ["0", "4294967290"],
                {"last": true},
                4_294_967_295_u32
            ]),
            json!([3, ["0", "2"]]),
        ]
    );
    Ok(())
}

#[test]
fn the_indexes_of_a_dense_array_are_not_kept_while_it_is_cloned() -> TestResult {
    // The two arrays take 16 MB each. Listing a million indexes as strings would take about
    // 50 MB more.
    let mut options = options(&bundle(
        "const list = []; for (let index = 0; index < 1e6; index++) list.push(index);
        const copy = structuredClone(list);
        log([copy.length, copy[999999]]);",
    ));
    options.limits.memory_bytes = 64 * 1024 * 1024;
    assert_eq!(read(options)?, [json!([1_000_000, 999_999])]);
    Ok(())
}

#[test]
fn types_are_told_by_the_object_and_not_by_what_it_says() -> TestResult {
    let logged = logged(&format!(
        r"{TYPE}
        // The right object behind the wrong prototype.
        const genuine = [new Map([[1, 2]]), new Set([1]), new Date(1), /x/g];
        for (const prototype of [null, Object.prototype, Array.prototype, WeakMap.prototype])
            log(genuine.map((value) => type(structuredClone(Object.setPrototypeOf(value, prototype)))));

        // The wrong object behind the right prototype or tag, or with a liar for a tag.
        const fakes = [Map, Set, Date, RegExp, Error, ArrayBuffer, Uint8Array, DataView, Boolean, WeakMap, Response]
            .map((made) => Object.assign(Object.create(made.prototype), {{ own: 1 }}));
        fakes.push({{ own: 1, [Symbol.toStringTag]: 'Map' }});
        fakes.push(Object.defineProperty({{ own: 1 }}, Symbol.toStringTag, {{ get() {{ throw 'asked'; }} }}));
        log([...new Set(fakes.map((value) => JSON.stringify(structuredClone(value))))]);
        for (const type of [Map, Set, Date, RegExp])
            Object.defineProperty(type, Symbol.hasInstance, {{ value: () => {{ throw 'asked'; }} }});
        log([type(structuredClone(new Map())), type(structuredClone({{}}))]);
        // A prototype is no instance of its type.
        log([RegExp, Map, Date].map(({{ prototype }}) => type(structuredClone(prototype))));"
    ))?;
    let types = json!(["Map", "Set", "Date", "RegExp"]);
    assert_eq!(
        logged,
        [
            types.clone(),
            types.clone(),
            types.clone(),
            types,
            json!(["{\"own\":1}"]),
            json!(["Map", "Object"]),
            json!(["Object", "Object", "Object"]),
        ]
    );
    Ok(())
}

#[test]
fn functions_symbols_and_host_objects_are_refused_with_a_data_clone_error() -> TestResult {
    let logged = logged(&format!(
        r"{TYPE}
        const controller = new AbortController(), weak = {{}};
        // No harmless method tells these once their prototype is gone.
        const byPrototype = {{
            promise: Promise.resolve(), generator: (function* () {{}})(), asyncGenerator: (async function* () {{}})(),
            arrayIterator: [].values(), mapIterator: new Map().keys(), paramsIterator: new URLSearchParams().keys(),
            formIterator: new FormData().keys(),
        }};
        const refused = {{
            function: () => {{}}, class: class {{}}, symbol: Symbol(), boxedSymbol: Object(Symbol()),
            raw: JSON.rawJSON('1'), weakMap: new WeakMap(), weakSet: new WeakSet(), weakRef: new WeakRef(weak),
            registry: new FinalizationRegistry(() => {{}}), stack: new DisposableStack(),
            asyncStack: new AsyncDisposableStack(), shared: new SharedArrayBuffer(1),
            event: new Event('x'), target: new EventTarget(), ownTarget: new (class extends EventTarget {{}})(),
            controller, signal: controller.signal, url: new URL('https://a/'), params: new URLSearchParams(),
            encoder: new TextEncoder(), decoder: new TextDecoder(), headers: new Headers(),
            request: new Request('https://a/'), response: new Response(),
            readable: new ReadableStream(), reader: new ReadableStream().getReader(),
            chunks: new ReadableStream().values(), writable: new WritableStream(),
            writer: new WritableStream().getWriter(), transform: new TransformStream(),
            encoding: new TextEncoderStream(), decoding: new TextDecoderStream(),
            counting: new CountQueuingStrategy({{ highWaterMark: 1 }}), form: new FormData(),
            measuring: new ByteLengthQueuingStrategy({{ highWaterMark: 1 }}), crypto,
            controlled: (() => {{ let given; new ReadableStream({{ start(value) {{ given = value; }} }}); return given; }})(),
            sinking: (() => {{ let given; new WritableStream({{ start(value) {{ given = value; }} }}); return given; }})(),
            transforming: (() => {{ let given; new TransformStream({{ start(value) {{ given = value; }} }}); return given; }})(),
        }};
        const unexpected = [];
        const check = (name, value, ...how) => {{
            const result = refusal(value);
            if (result !== '{REFUSED}') unexpected.push([name, ...how, result]);
        }};
        for (const [name, value] of Object.entries(byPrototype)) check(name, value);
        for (const [name, value] of Object.entries(refused)) {{
            check(name, value);
            if (typeof value !== 'object') continue;
            for (const prototype of [null, Object.prototype])
                if (Reflect.setPrototypeOf(value, prototype)) check(name, value, 'bare');
        }}
        check('handle', __dekto);
        check('view of shared', new Uint8Array(new SharedArrayBuffer(1)));
        check('nested', {{ list: [new Map([[1, {{ deep: () => {{}} }}]])] }});
        log([Object.keys(refused).length, unexpected]);"
    ))?;
    assert_eq!(logged, [json!([39, []])]);
    Ok(())
}

#[test]
fn a_host_object_made_after_the_first_clone_is_refused_too() -> TestResult {
    let logged = logged(&format!(
        r"{TYPE}
        structuredClone(1);
        log([refusal(Object.setPrototypeOf(new TransformStream(), null)),
            refusal(Object.setPrototypeOf(crypto, null))]);"
    ))?;
    assert_eq!(logged, [json!([REFUSED, REFUSED])]);
    Ok(())
}

#[test]
fn a_blob_and_a_file_are_cloned_with_their_bytes_type_and_name() -> TestResult {
    let logged = logged(
        r"
        const blob = new Blob(['ab'], { type: 'a/b' });
        const file = new File(['cde'], 'n', { type: 'c/d', lastModified: 5 });
        class Mine extends File {}
        const mine = Object.assign(new Mine(['f'], 'm'), { extra: 1 });
        const [first, second, third] = structuredClone([blob, file, mine]);
        const shared = structuredClone({ one: blob, map: new Map([[1, blob]]) });
        // The wrong prototype, or the right one over nothing.
        const bare = structuredClone(Object.setPrototypeOf(new Blob(['xyz']), null));
        const fake = structuredClone(Object.assign(Object.create(Blob.prototype), { own: 1 }));
        log([first !== blob, first.constructor === Blob, first.type, second.constructor === File, second.name,
            second.lastModified, second.type, third.constructor === File, third.extra === undefined,
            shared.one === shared.map.get(1), shared.one === blob, bare instanceof Blob && bare.size, fake]);
        Promise.all([first, second, third].map((copy) => copy.text())).then(log);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                true, true, "a/b", true, "n", 5, "c/d", true, true, true, false, 3, {"own": 1}
            ]),
            json!(["ab", "cde", "f"]),
        ]
    );
    Ok(())
}

#[test]
fn errors_keep_their_type_message_cause_and_stack() -> TestResult {
    let logged = logged(
        r"
        const describe = (error) => [Object.getPrototypeOf(error).constructor.name, error.message, Object.keys(error)];
        const types = [Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError];
        log(types.map((type) => describe(structuredClone(new type('text'))).join()));
        const range = new RangeError('wrong', { cause: { code: [1] } });
        range.code = 'dropped';
        const copy = structuredClone(range);
        log([copy !== range, copy.cause, copy.cause !== range.cause, copy.stack === range.stack, copy.stack.length > 0,
            Object.getOwnPropertyDescriptor(copy, 'message'), Object.getOwnPropertyDescriptor(copy, 'cause').enumerable,
            'cause' in structuredClone(new Error('none')), Object.hasOwn(structuredClone(new Error()), 'message')]);

        // The name is read like any property, so a class of the app's becomes what it says.
        class Custom extends Error { name = 'TypeError'; }
        class Unknown extends TypeError { name = 'Unknown'; }
        log([new Custom('a'), new Unknown('b'), new AggregateError([1], 'c')].map((error) => describe(structuredClone(error)).join()));

        // Accessors are not called, and a message is converted.
        const odd = new Error();
        for (const key of ['message', 'cause', 'stack'])
            Object.defineProperty(odd, key, { get() { throw 'asked'; } });
        const plain = structuredClone(odd);
        log([Object.hasOwn(plain, 'message'), Object.hasOwn(plain, 'cause')]);
        const converted = new Error();
        converted.message = { toString: () => 'converted' };
        converted.stack = 'own stack';
        log([structuredClone(converted).message, structuredClone(converted).stack]);
        converted.message = Symbol('no text');
        log(thrown(() => structuredClone(converted)).split(':')[0]);

        const aborted = new DOMException('stopped', 'AbortError'), exception = structuredClone(aborted);
        log([exception instanceof DOMException, exception !== aborted, exception.name, exception.message, exception.code,
            exception.stack === aborted.stack]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "Error,text,",
                "EvalError,text,",
                "RangeError,text,",
                "ReferenceError,text,",
                "SyntaxError,text,",
                "TypeError,text,",
                "URIError,text,"
            ]),
            json!([
                true, {"code": [1]}, true, true, true,
                {"value": "wrong", "writable": true, "enumerable": false, "configurable": true},
                false, false, false
            ]),
            json!(["TypeError,a,", "Error,b,", "Error,c,"]),
            json!([false, false]),
            json!(["converted", "own stack"]),
            json!("TypeError"),
            json!([true, true, "AbortError", "stopped", 20, true]),
        ]
    );
    Ok(())
}

#[test]
fn buffers_are_copied_and_views_of_one_keep_sharing_it() -> TestResult {
    let logged = logged(&format!(
        r"{TYPE}
        const buffer = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]).buffer;
        const copy = structuredClone({{ bytes: new Uint8Array(buffer, 1, 2), data: new DataView(buffer, 4, 3), buffer,
            wide: new Uint16Array(buffer, 2) }});
        new Uint8Array(buffer).fill(0);
        log([copy.buffer !== buffer, [copy.bytes, copy.data, copy.wide].every((view) => view.buffer === copy.buffer),
            [...new Uint8Array(copy.buffer)], [...copy.bytes], copy.data.byteOffset, copy.data.byteLength, copy.wide.length]);

        const types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
            Float16Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array];
        log(types.every((type) => {{
            const one = type.name.startsWith('Big') ? 1n : 1, view = structuredClone(new type([one, one]));
            return Object.getPrototypeOf(view) === type.prototype && view.length === 2 && view[1] === one;
        }}));
        class Own extends Uint8Array {{ get byteLength() {{ throw 'asked'; }} }}
        log([Object.getPrototypeOf(structuredClone(new Own(3))) === Uint8Array.prototype, structuredClone(new Uint8Array()).length]);

        const gone = new ArrayBuffer(8), views = [new Uint8Array(gone), new Uint8Array(gone, 0, 0), new DataView(gone)];
        gone.transfer();
        log([gone, ...views].map((value) => refusal(value)));"
    ))?;
    assert_eq!(
        logged,
        [
            json!([true, true, [1, 2, 3, 4, 5, 6, 7, 8], [2, 3], 4, 3, 3]),
            json!(true),
            json!([true, 0]),
            json!([REFUSED, REFUSED, REFUSED, REFUSED]),
        ]
    );
    Ok(())
}

#[test]
fn a_resizable_buffer_stays_resizable_and_its_views_follow_it() -> TestResult {
    let logged = logged(&format!(
        r"{TYPE}
        const buffer = new ArrayBuffer(8, {{ maxByteLength: 16 }});
        const copy = structuredClone([buffer, new Uint8Array(buffer, 1), new Uint8Array(buffer, 0, 4), new DataView(buffer, 2),
            new Uint16Array(buffer)]);
        copy[0].resize(13);
        log([copy[0].resizable, copy[0].maxByteLength, buffer.byteLength, copy[1].length, copy[2].length,
            copy[3].byteLength, copy[4].length]);
        const views = [new Uint8Array(buffer, 4), new Uint8Array(buffer, 4, 2), new DataView(buffer, 4, 2)];
        buffer.resize(3);
        log([...views.map((view) => refusal(view)), structuredClone(buffer).byteLength]);

        // The getter makes the buffer longer once it was copied, so the copy does not hold the view.
        const grown = (view) => [buffer, {{ get x() {{ buffer.resize(8); return 1; }} }}, view];
        log(views.map((view) => {{ buffer.resize(3); return refusal(grown(view)); }}));
        buffer.resize(3);
        log(structuredClone(grown(views[0]), {{ transfer: [buffer] }})[2].length);"
    ))?;
    assert_eq!(
        logged,
        [
            json!([true, 16, 8, 12, 4, 11, 6]),
            json!([REFUSED, REFUSED, REFUSED, 3]),
            json!([REFUSED, REFUSED, REFUSED]),
            json!(4),
        ]
    );
    Ok(())
}

#[test]
fn a_transferred_buffer_is_moved_into_every_place_that_held_it() -> TestResult {
    let logged = logged(
        r"
        const buffer = new Uint8Array([1, 2, 3, 4]).buffer, unused = new ArrayBuffer(2);
        const view = new Uint8Array(buffer, 1, 2);
        const copy = structuredClone({
            list: ['a', buffer, view, 'z'], map: new Map([[1, 1], [buffer, view], [2, 2]]),
            set: new Set([1, view, 2]), error: new Error('', { cause: buffer }), copied: new Uint8Array([9]),
        }, { transfer: new Set([buffer, unused]) });
        const [, moved, bytes] = copy.list;
        log([buffer.detached, view.length, unused.detached, [...new Uint8Array(moved)], [...bytes], bytes.buffer === moved]);
        log([Object.keys(copy.list), copy.map.get(moved) === bytes, [...copy.map.keys()].indexOf(moved),
            [...copy.set].indexOf(bytes), copy.error.cause === moved, Object.keys(copy.error), [...copy.copied]]);

        const root = new ArrayBuffer(8, { maxByteLength: 16 });
        const own = structuredClone(root, { transfer: [root] });
        log([own.byteLength, own.maxByteLength, root.detached]);

        // Only the first thing that holds it has been met when the getter changes the bytes.
        const late = new Uint8Array(2);
        const changed = structuredClone([late, { get x() { late[0] = 7; return 1; } }], { transfer: [late.buffer] });
        log([...changed[0]]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([true, 0, true, [1, 2, 3, 4], [2, 3], true]),
            json!([["0", "1", "2", "3"], true, 1, 1, true, [], [9]]),
            json!([8, 16, true]),
            json!([7, 0]),
        ]
    );
    Ok(())
}

#[test]
fn a_refused_transfer_moves_nothing() -> TestResult {
    let logged = logged(&format!(
        r"{TYPE}
        const buffer = new ArrayBuffer(4), fixed = new ArrayBuffer(4).transferToImmutable(), gone = new ArrayBuffer(4);
        gone.transfer();
        log([[buffer, buffer], [buffer, {{}}], [buffer, () => {{}}], [buffer, new Uint8Array(buffer)], [buffer, new ReadableStream()],
            [buffer, new SharedArrayBuffer(1)], [buffer, fixed], [buffer, gone]]
            .map((transfer) => refusal(1, {{ transfer }})));
        log([refusal([buffer, () => {{}}], {{ transfer: [buffer] }}), fixed.byteLength, buffer.detached]);

        // A getter takes a buffer away before it can be moved.
        const other = new ArrayBuffer(4), resizable = new ArrayBuffer(8, {{ maxByteLength: 8 }});
        log([refusal([buffer, {{ get x() {{ other.transfer(); return 1; }} }}], {{ transfer: [buffer, other] }}),
            refusal([buffer, new Uint8Array(resizable, 0, 4), {{ get x() {{ resizable.resize(2); return 1; }} }}],
                {{ transfer: [buffer, resizable] }}),
            buffer.detached, resizable.detached]);"
    ))?;
    assert_eq!(
        logged,
        [
            json!(vec![REFUSED; 8]),
            json!([REFUSED, 4, false]),
            json!([REFUSED, REFUSED, false, false]),
        ]
    );
    Ok(())
}

#[test]
fn arguments_are_checked_as_web_idl_orders_them() -> TestResult {
    let logged = logged(
        r"
        log([() => structuredClone(), () => structuredClone(1, 1), () => structuredClone(1, { transfer: null }),
            () => structuredClone(1, { transfer: 1 }), () => structuredClone(1, { transfer: {} }),
            () => structuredClone(1, { transfer: [1] }), () => new structuredClone(1)]
            .map((attempt) => thrown(attempt).split(':')[0]));
        log([structuredClone(undefined) === undefined, structuredClone(1, null), structuredClone(1, {}),
            structuredClone(1, { transfer: undefined }), structuredClone(1, { transfer: [] })]);
        // The list is read before the value.
        const read = [];
        structuredClone({ get value() { read.push('value'); } },
            { get transfer() { read.push('transfer'); return { *[Symbol.iterator]() { read.push('next'); } }; } });
        log(read);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(vec!["TypeError"; 7]),
            json!([true, 1, 1, 1, 1]),
            json!(["transfer", "next", "value"]),
        ]
    );
    Ok(())
}

#[test]
fn a_proxy_is_read_through_its_traps() -> TestResult {
    // The standard refuses one, but no built-in of the language tells it from its target.
    let logged = logged(
        r"
        const traps = [];
        const handler = { get: (target, key) => { traps.push(key); return target[key]; } };
        log([structuredClone(new Proxy({ a: 1 }, handler)), structuredClone(new Proxy([1, 2], {})), traps]);
        const revocable = Proxy.revocable([], {});
        revocable.revoke();
        log(thrown(() => structuredClone(revocable.proxy)).split(':')[0]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([{"a": 1}, [1, 2], ["a"]]), json!("TypeError")]
    );
    Ok(())
}

#[test]
fn structured_clone_loaded_after_a_bundle_patched_everything_still_works() -> TestResult {
    let logged = logged(&format!(
        r"{KINDS}{POISON}
        const CLONE = ['structuredClone'], out = {{ __proto__: null, unloaded: kinds(CLONE).join() }};
        const buffer = new ArrayBuffer(4, {{ maxByteLength: 8 }}), moved = new ArrayBuffer(2);
        const source = {{ __proto__: null, list: [1, , 'x'], map: new Map([[1, new Set([2])]]), date: new Date(7),
            pattern: /a/gi, boxed: Object(5n), error: new RangeError('text', {{ cause: 1 }}),
            exception: new DOMException('m', 'AbortError'), bytes: new Uint16Array(buffer), data: new DataView(buffer), moved }};
        source.self = source;
        const transfer = {{ __proto__: null, transfer: {{ __proto__: null, [Symbol.iterator]: () => {{
            let left = 1;
            return {{ __proto__: null, next: () => ({{ __proto__: null, done: left-- === 0, value: moved }}) }};
        }} }} }};
        const weak = new WeakMap(), response = new Response(), wrong = [() => {{}}, weak, response];
        const getter = (type, key) => getOwnPropertyDescriptor(type.prototype, key).get;
        const eachEntry = Map.prototype.forEach, hasValue = Set.prototype.has, timeOf = Date.prototype.getTime,
            patternOf = getter(RegExp, 'source'), nameOf = getter(DOMException, 'name'), bigOf = BigInt.prototype.valueOf,
            detachedOf = getter(ArrayBuffer, 'detached'), RangePrototype = RangeError.prototype, {{ getPrototypeOf }} = Object,
            typed = getPrototypeOf(Uint8Array), countOf = getter(typed, 'length'), sizeOf = getter(DataView, 'byteLength');
        const types = [Map, Set, WeakMap, WeakSet, WeakRef, Date, RegExp, String, Boolean, BigInt, ArrayBuffer,
            SharedArrayBuffer, DataView, typed, Uint8Array, Uint16Array, DOMException, EventTarget, Event, Headers, Request,
            Response, URL, URLSearchParams, AbortController, TextEncoder, TextDecoder, JSON, FinalizationRegistry,
            DisposableStack, AsyncDisposableStack], prototypes = [];
        for (let index = 0; index < types.length; index++)
            if (types[index].prototype !== undefined) prototypes[prototypes.length] = types[index].prototype;
        for (let index = 0; index < prototypes.length; index++) types[types.length] = prototypes[index];
        let asked = 0;
        Error.prepareStackTrace = () => {{ asked++; return 'asked'; }};
        poisonAll(types, ['value', 'get', 'set', 'writable', 'enumerable', 'configurable', 'kind', 'source', 'target',
            'names', 'transfer', 'at', 'count', 'dense', 'late', 'top', 'memory', 'maxByteLength', '0', '1', '2'],
            ['Map', 'Set', 'Date', 'RegExp', 'Object', 'String', 'ArrayBuffer', 'Uint8Array', 'Uint16Array', 'DataView',
            'DOMException', 'RangeError', 'WeakMap', 'JSON', 'Response']);

        const copy = structuredClone(source, transfer);
        out.asked = asked;
        out.list = copy.list[0] + '|' + copy.list.length + '|' + copy.list[2];
        apply(eachEntry, copy.map, [(value, key) => {{ out.map = key + ' ' + apply(hasValue, value, [2]); }}]);
        out.date = apply(timeOf, copy.date, []);
        out.pattern = apply(patternOf, copy.pattern, []);
        out.big = apply(bigOf, copy.boxed, []) === 5n;
        out.error = getPrototypeOf(copy.error) === RangePrototype && copy.error.message + copy.error.cause;
        out.exception = apply(nameOf, copy.exception, []);
        out.views = apply(countOf, copy.bytes, []) + ' ' + apply(sizeOf, copy.data, []);
        out.moved = [apply(detachedOf, moved, []) + ' ' + apply(detachedOf, copy.moved, [])][0];
        out.self = copy.self === copy && getPrototypeOf(copy) !== null;
        out.refused = '';
        for (let index = 0; index < 3; index++)
            try {{ structuredClone(wrong[index]); }}
            catch (error) {{ out.refused += apply(nameOf, error, []) + ' '; }}
        write(stringify(out));"
    ))?;
    assert_eq!(
        logged,
        [json!({
            "unloaded": "accessor", "asked": 0, "list": "1|3|x", "map": "1 true", "date": 7,
            "pattern": "a", "big": true, "error": "text1", "exception": "AbortError",
            "views": "2 4", "moved": "true false", "self": true,
            "refused": "DataCloneError DataCloneError DataCloneError ",
        })]
    );
    Ok(())
}

#[test]
fn running_out_of_stack_never_changes_what_is_cloned() -> TestResult {
    // The type tests are calls that throw, so one that throws for want of stack must not
    // pass for a "no".
    let logged = logged(
        r"
        const source = [new Map([[1, { date: new Date(1) }]]), new Set([1]), /x/g, Object(1n), new WeakMap()];
        const texts = new Set();
        let wrong = 0, right = 0;
        const attempt = (value, good) => {
            try { if (good(structuredClone(value))) right++; else wrong++; }
            catch (error) { texts.add(error.name); }
        };
        const dive = () => {
            try { dive(); } catch (_) {}
            if (right > 200) return;
            attempt(source[0], (copy) => copy instanceof Map && copy.get(1).date instanceof Date);
            attempt(source[1], (copy) => copy instanceof Set && copy.has(1));
            attempt(source[2], (copy) => copy instanceof RegExp && copy.flags === 'g');
            attempt(source[3], (copy) => typeof copy.valueOf() === 'bigint');
            attempt(source[4], () => false);
        };
        structuredClone(1);
        const limit = Error.stackTraceLimit;
        dive();
        log([right > 200, wrong, [...texts].sort(), Error.stackTraceLimit === limit]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([true, 0, ["DataCloneError", "RangeError"], true])]
    );
    Ok(())
}

#[test]
fn loading_structured_clone_loads_no_other_file() {
    let unused = heap_after("");
    let loaded = heap_after("structuredClone({});");
    let readable = heap_after("ReadableStream;");
    assert!(loaded > unused, "{unused} -> {loaded}");
    assert!(loaded < readable, "{loaded} is not under {readable}");
}
