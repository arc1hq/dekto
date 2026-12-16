//! The web globals `web.js` installs before every bundle: their shape, what a bundle can
//! reach, and their behaviour, run as whole bundles on the virtual clock.

use super::*;
use serde_json::{Value as Json, json};

/// Defines `log(value)`, which logs `JSON.stringify(value)`, and `thrown(f)`, which returns
/// `"<name>: <message>"` for what `f` throws, or `"returned"`.
const HELPERS: &str = r"
    const log = (value) => console.log(JSON.stringify(value));
    const thrown = (f) => {
        try { f(); return 'returned'; }
        catch (error) { return `${error.name}: ${error.message}`; }
    };
";

/// Runs `body` as a bundle on the virtual clock until it idles, and returns each value it
/// logged. An uncaught exception fails the test.
pub(super) fn logged(body: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    read(options(&bundle(body)))
}

/// `body` after [`HELPERS`], the bundle [`logged`] runs.
pub(super) fn bundle(body: &str) -> String {
    format!("{HELPERS}\n{body}")
}

/// [`logged`] for `options` whose source is a [`bundle`].
pub(super) fn read(options: Options) -> Result<Vec<Json>, Box<dyn StdError>> {
    let (outputs, _) = manual_options(options, vec![])?;
    if let Some(exception) = outputs
        .iter()
        .find(|output| matches!(output, Output::Exception { .. }))
    {
        return Err(format!("the bundle threw: {exception:?}").into());
    }
    console_text(&outputs)
        .into_iter()
        .map(|text| serde_json::from_str(text).map_err(Into::into))
        .collect()
}

/// Logs, for each global named in the JS array `names`, its property attributes, `name`,
/// `length`, prototype members (a method's length, or its accessor kind), statics,
/// enumerable members and `Symbol.toStringTag` descriptor, and returns that object.
pub(super) fn shapes(names: &str) -> Result<Json, Box<dyn StdError>> {
    let mut logged = logged(&format!("const names = {names};\n{SHAPES}"))?;
    Ok(logged.pop().ok_or("nothing was logged")?)
}

const SHAPES: &str = r"
        const member = (owner, key) => {
            const property = Object.getOwnPropertyDescriptor(owner, key);
            if ('value' in property)
                return typeof property.value === 'function' ? property.value.length : 'constant';
            return property.set ? 'get/set' : 'get';
        };
        const shapes = {};
        for (const name of names) {
            const global = Object.getOwnPropertyDescriptor(globalThis, name);
            const type = global.value;
            const members = {}, statics = {}, enumerable = [];
            for (const key of Reflect.ownKeys(type.prototype)) {
                if (typeof key === 'symbol' || key === 'constructor') continue;
                members[key] = member(type.prototype, key);
                if (Object.getOwnPropertyDescriptor(type.prototype, key).enumerable) enumerable.push(key);
            }
            for (const key of Reflect.ownKeys(type))
                if (!['length', 'name', 'prototype'].includes(key)) statics[key] = member(type, key);
            shapes[name] = {
                property: [global.writable, global.enumerable, global.configurable],
                name: type.name, length: type.length, members, statics, enumerable,
                tag: Object.getOwnPropertyDescriptor(type.prototype, Symbol.toStringTag),
            };
        }
        log(shapes);
";

pub(super) const GET: &str = "get";
const BOTH: &str = "get/set";

/// A global's `Symbol.toStringTag` descriptor, as Web IDL defines it.
pub(super) fn tag(name: &str) -> Json {
    json!({"value": name, "writable": false, "enumerable": false, "configurable": true})
}

/// Writable, not enumerable, configurable: how the globals are defined.
pub(super) fn global() -> Json {
    json!([true, false, true])
}

#[test]
fn the_event_and_abort_globals_have_the_standard_shape() -> TestResult {
    let (get, both, global) = (GET, BOTH, global());
    let shapes = shapes("['Event', 'EventTarget', 'AbortController', 'AbortSignal']")?;
    assert_eq!(
        shapes,
        json!({
            "Event": {
                "property": global, "name": "Event", "length": 1, "tag": tag("Event"),
                "members": {
                    "type": get, "target": get, "srcElement": get, "currentTarget": get,
                    "composedPath": 0, "eventPhase": get, "stopPropagation": 0,
                    "cancelBubble": both, "stopImmediatePropagation": 0, "bubbles": get,
                    "cancelable": get, "returnValue": both, "preventDefault": 0,
                    "defaultPrevented": get, "composed": get, "isTrusted": get,
                    "timeStamp": get, "NONE": "constant", "CAPTURING_PHASE": "constant",
                    "AT_TARGET": "constant", "BUBBLING_PHASE": "constant",
                },
                "statics": {
                    "NONE": "constant", "CAPTURING_PHASE": "constant",
                    "AT_TARGET": "constant", "BUBBLING_PHASE": "constant",
                },
                "enumerable": ["NONE", "CAPTURING_PHASE", "AT_TARGET", "BUBBLING_PHASE"],
            },
            "EventTarget": {
                "property": global, "name": "EventTarget", "length": 0, "tag": tag("EventTarget"),
                "members": {"addEventListener": 2, "removeEventListener": 2, "dispatchEvent": 1},
                "statics": {}, "enumerable": [],
            },
            "AbortController": {
                "property": global, "name": "AbortController", "length": 0,
                "tag": tag("AbortController"),
                "members": {"signal": get, "abort": 0}, "statics": {}, "enumerable": [],
            },
            "AbortSignal": {
                "property": global, "name": "AbortSignal", "length": 0, "tag": tag("AbortSignal"),
                "members": {"aborted": get, "reason": get, "throwIfAborted": 0, "onabort": both},
                "statics": {"abort": 0, "timeout": 1, "any": 1}, "enumerable": [],
            },
        })
    );
    Ok(())
}

#[test]
fn the_url_and_text_globals_have_the_standard_shape() -> TestResult {
    let (get, both, global) = (GET, BOTH, global());
    let shapes = shapes("['URL', 'URLSearchParams', 'TextEncoder', 'TextDecoder']")?;
    assert_eq!(
        shapes,
        json!({
            "URL": {
                "property": global, "name": "URL", "length": 1, "tag": tag("URL"),
                "members": {
                    "href": both, "origin": get, "protocol": both, "username": both,
                    "password": both, "host": both, "hostname": both, "port": both,
                    "pathname": both, "search": both, "searchParams": get, "hash": both,
                    "toString": 0, "toJSON": 0,
                },
                "statics": {"parse": 1, "canParse": 1}, "enumerable": [],
            },
            "URLSearchParams": {
                "property": global, "name": "URLSearchParams", "length": 0,
                "tag": tag("URLSearchParams"),
                "members": {
                    "size": get, "append": 2, "delete": 1, "get": 1, "getAll": 1, "has": 1,
                    "set": 2, "sort": 0, "forEach": 1, "entries": 0, "keys": 0, "values": 0,
                    "toString": 0,
                },
                "statics": {}, "enumerable": [],
            },
            "TextEncoder": {
                "property": global, "name": "TextEncoder", "length": 0, "tag": tag("TextEncoder"),
                "members": {"encoding": get, "encode": 0, "encodeInto": 2}, "statics": {}, "enumerable": [],
            },
            "TextDecoder": {
                "property": global, "name": "TextDecoder", "length": 0, "tag": tag("TextDecoder"),
                "members": {"encoding": get, "fatal": get, "ignoreBOM": get, "decode": 0},
                "statics": {}, "enumerable": [],
            },
        })
    );
    Ok(())
}

#[test]
fn the_globals_link_their_prototypes_and_refuse_misuse() -> TestResult {
    let logged = logged(
        r"
        const iterator = new URLSearchParams().keys();
        const arrayIterator = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
        const getter = (type, key) => Object.getOwnPropertyDescriptor(type.prototype, key).get;
        log([
            Object.getPrototypeOf(AbortSignal) === EventTarget,
            Object.getPrototypeOf(AbortSignal.prototype) === EventTarget.prototype,
            URLSearchParams.prototype[Symbol.iterator] === URLSearchParams.prototype.entries,
            Object.prototype.toString.call(iterator),
            Object.getPrototypeOf(Object.getPrototypeOf(iterator)) === arrayIterator,
            Object.hasOwn(Object.getPrototypeOf(iterator), 'constructor'),
            Object.getOwnPropertyDescriptor(Event, 'AT_TARGET'),
            [typeof DOMException, typeof atob, typeof btoa],
            [new URL('https://a/'), new URLSearchParams('a=b'), new AbortController(),
                AbortSignal.abort(), new Event('x'), new EventTarget(), new TextEncoder(),
                new TextDecoder(), iterator].map((value) => Reflect.ownKeys(value).length),
        ]);
        log([
            thrown(() => new AbortSignal()),
            thrown(() => AbortController()),
            thrown(() => new URL()),
            thrown(() => new Event()),
            thrown(() => new URLSearchParams().append('a')),
            thrown(() => new EventTarget().addEventListener('a')),
            thrown(() => getter(URL, 'href').call({})),
            thrown(() => getter(AbortSignal, 'aborted').call(new EventTarget())),
            thrown(() => TextEncoder.prototype.encode.call({})),
            thrown(() => TextDecoder.prototype.decode.call({})),
            thrown(() => URLSearchParams.prototype.entries.call({})),
            thrown(() => EventTarget.prototype.dispatchEvent.call({}, new Event('x'))),
            thrown(() => iterator.next.call({})),
        ]);
        ",
    )?;
    assert_eq!(
        logged[0],
        json!([
            true,
            true,
            true,
            "[object URLSearchParams Iterator]",
            true,
            false,
            {"value": 2, "writable": false, "enumerable": true, "configurable": false},
            ["function", "function", "function"],
            [0, 0, 0, 0, 0, 0, 0, 0, 0],
        ])
    );
    let refusals = logged[1].as_array().ok_or("expected an array")?;
    assert_eq!(refusals[0], "TypeError: Illegal constructor");
    assert_eq!(
        refusals[2],
        "TypeError: URL requires 1 argument, but only 0 present"
    );
    assert_eq!(
        refusals[3],
        "TypeError: Event requires 1 argument, but only 0 present"
    );
    assert_eq!(
        refusals[4],
        "TypeError: append requires 2 arguments, but only 1 present"
    );
    assert_eq!(
        refusals[5],
        "TypeError: addEventListener requires 2 arguments, but only 1 present"
    );
    for refusal in refusals {
        assert!(
            refusal
                .as_str()
                .is_some_and(|text| text.starts_with("TypeError: ")),
            "{refusal}"
        );
    }
    Ok(())
}

#[test]
fn a_bundle_cannot_reach_the_web_helpers_through_any_object() -> TestResult {
    // A stack trace's call sites expose the functions on the stack. The engine leaves out
    // the native function that threw, and no bundle code runs inside a helper, so a helper
    // is never among them.
    let logged = logged(
        r"
        const sites = [];
        Error.prepareStackTrace = (error, list) => {
            for (const site of list) sites.push([site.isNative(), site.getFileName()]);
            return '';
        };
        const url = new URL('https://a/');
        const attempts = [() => new URL('not a url'), () => { url.href = 'nope'; },
            () => new TextDecoder('utf-8', { fatal: true }).decode(new Uint8Array([0xff])),
            () => url.searchParams.append('a', 'x'.repeat(40000)), () => new URL(1, 'nope')];
        for (const attempt of attempts) try { attempt(); } catch (_) {}
        Error.prepareStackTrace = undefined;
        log([sites.filter((site) => site[0]).length, [...new Set(sites.map((site) => site[1]))].sort()]);
        const seen = new Set(), found = [];
        const visit = (value, path, depth) => {
            if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return;
            if (seen.has(value) || depth > 6) return;
            seen.add(value);
            for (const key of Reflect.ownKeys(value)) {
                const name = String(key);
                if (['parseUrl', 'setUrl', 'formParse', 'formSerialize', 'utf8Encode',
                    'utf8Decode', 'web', 'streams', 'transforms', 'isHost', 'tellBy', 'randomBytes', 'builtins', 'internals', 'microtask',
                    'PromiseType', 'requests', 'writes', 'aborter', 'finished', 'loaders', 'blobs', 'storageOf',
                    'newUuid', 'encodeForm', 'cloneBlob', 'native', 'sockets', 'trust', 'headerList', 'anyBlob',
                    'buffered'].includes(name))
                    found.push(`${path}.${name}`);
                const property = Object.getOwnPropertyDescriptor(value, key);
                if ('value' in property) visit(property.value, `${path}.${name}`, depth + 1);
                visit(property.get, `${path}.${name}[get]`, depth + 1);
                visit(property.set, `${path}.${name}[set]`, depth + 1);
            }
            visit(Object.getPrototypeOf(value), `${path}.__proto__`, depth + 1);
        };
        const controller = new AbortController();
        // Before the first read of a stream global, through its accessor, and after it.
        visit(globalThis, 'globalThis', 0);
        let given;
        const stream = new ReadableStream({ start(value) { given = value; } });
        let writing, transforming;
        const form = new FormData();
        form.append('f', new Blob(['x']));
        const writable = new WritableStream({ start(value) { writing = value; } });
        const transform = new TransformStream({ start(value) { transforming = value; } });
        seen.clear();
        visit(globalThis, 'globalThis', 0);
        const samples = { url, params: url.searchParams, iterator: url.searchParams.entries(),
            controller, signal: controller.signal, any: AbortSignal.any([controller.signal]),
            timeout: AbortSignal.timeout(1), event: new Event('x'), encoder: new TextEncoder(),
            decoder: new TextDecoder(), given, reader: stream.getReader(),
            chunks: new ReadableStream().values(), branches: new ReadableStream().tee(),
            writable, writing, writer: writable.getWriter(), transform, transforming,
            encoding: new TextEncoderStream(), decoding: new TextDecoderStream(),
            counting: new CountQueuingStrategy({ highWaterMark: 1 }), crypto,
            copy: structuredClone({ error: new Error('x'), map: new Map([[1, new Date(0)]]) }),
            blob: new Blob(['x']), file: new File(['x'], 'n'), form, fields: form.entries(), sent: new Response(form),
            socket: new WebSocket('wss://a.test/'), message: new MessageEvent('m'), close: new CloseEvent('c') };
        visit(samples, 'samples', 0);
        log(found);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([0, ["dekto:web", "test-bundle.js"]]), json!([])]
    );
    Ok(())
}

#[test]
fn urls_parse_resolve_and_keep_their_search_params_in_step() -> TestResult {
    let logged = logged(
        r"
        const url = new URL('../c/d?x=1&y=2#frag', 'https://user:pw@Example.com:8080/a/b/e');
        log([url.href, url.origin, url.protocol, url.username, url.password, url.host,
            url.hostname, url.port, url.pathname, url.search, url.hash]);
        const params = url.searchParams;
        const steps = [params === url.searchParams, params.get('x'), [...params.keys()]];
        params.append('z', 'a b&c');
        steps.push(url.search, url.href);
        url.search = '?q=%41';
        steps.push(params.get('q'), params.size, params === url.searchParams);
        url.href = 'http://h/p?m=1&m=2';
        steps.push(params.getAll('m'));
        params.delete('m');
        steps.push(url.href, url.search);
        url.search = 'k=v';
        steps.push(url.search, params.get('k'));
        params.set('k', 'w');
        steps.push(url.href);
        url.hash = 'h';
        url.pathname = '/other';
        steps.push(url.href, [...params]);
        log(steps);
        log([URL.canParse('nope'), URL.canParse('/x', 'https://a/'), URL.parse('nope'),
            URL.parse('/x', 'https://a/b').href, thrown(() => new URL('nope')),
            thrown(() => { url.href = 'nope'; }), url.href,
            JSON.stringify({ url: new URL('https://a/b') }), String(new URL('HTTPS://A/b'))]);
        ",
    )?;
    assert_eq!(
        logged[0],
        json!([
            "https://user:pw@example.com:8080/a/c/d?x=1&y=2#frag",
            "https://example.com:8080",
            "https:",
            "user",
            "pw",
            "example.com:8080",
            "example.com",
            "8080",
            "/a/c/d",
            "?x=1&y=2",
            "#frag"
        ])
    );
    assert_eq!(
        logged[1],
        json!([
            true,
            "1",
            ["x", "y"],
            "?x=1&y=2&z=a+b%26c",
            "https://user:pw@example.com:8080/a/c/d?x=1&y=2&z=a+b%26c#frag",
            "A",
            1,
            true,
            ["1", "2"],
            "http://h/p",
            "",
            "?k=v",
            "v",
            "http://h/p?k=w",
            "http://h/other?k=w#h",
            [["k", "w"]]
        ])
    );
    assert_eq!(
        logged[2],
        json!([
            false,
            true,
            null,
            "https://a/x",
            "TypeError: Invalid URL",
            "TypeError: Invalid URL",
            "http://h/other?k=w#h",
            r#"{"url":"https://a/b"}"#,
            "https://a/b"
        ])
    );
    Ok(())
}

#[test]
fn urls_stay_within_the_fetch_url_limit() -> TestResult {
    let logged = logged(
        r"
        const long = 'x'.repeat(40000);
        const limited = new URL('https://a/p?q=1');
        limited.pathname = long;
        limited.search = long;
        const unchanged = limited.href;
        log([unchanged, limited.searchParams.size,
            thrown(() => limited.searchParams.append('big', long)),
            thrown(() => limited.searchParams.set('q', long)),
            limited.href, limited.searchParams.toString(),
            URL.canParse(`https://a/${long}`), URL.parse(`https://a/${long}`),
            thrown(() => new URL(`https://a/${long}`))]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            "https://a/p?q=1",
            1,
            "RangeError: input is over the limit of 32768 bytes",
            "RangeError: input is over the limit of 32768 bytes",
            "https://a/p?q=1",
            "q=1",
            false,
            null,
            "RangeError: input is over the limit of 32768 bytes"
        ])]
    );
    Ok(())
}

#[test]
fn search_params_follow_the_url_standard() -> TestResult {
    let logged = logged(
        r"
        const entries = (params) => [...params];
        const sorted = new URLSearchParams('b=1&a=2&b=0&a=1&\u{1F600}=e&�=f');
        sorted.sort();
        const live = new URLSearchParams('a=1'), seen = [];
        for (const [name] of live) {
            seen.push(name);
            if (seen.length < 3) live.append(`n${seen.length}`, '');
        }
        const many = new URLSearchParams('a=1&a=2&b=3');
        const checks = [many.has('a', '2'), many.has('a', '3'), many.has('a', undefined), many.size];
        many.delete('a', '1');
        checks.push(many.toString());
        const replaced = new URLSearchParams('a=1&b=2&a=3');
        replaced.set('a', 'x');
        const visited = [];
        replaced.forEach(function (value, name, owner) { visited.push([value, name, owner === replaced, this]); }, 'self');
        log([
            entries(sorted), sorted.toString(), seen,
            entries(new URLSearchParams('?a=b&c&=d&e=f=g&&+%zz=%41+')),
            entries(new URLSearchParams({ x: '1', y: 2 })),
            entries(new URLSearchParams([['a', '1'], new Set(['b', '2'])])),
            entries(new URLSearchParams(sorted)).length,
            entries(new URLSearchParams([['\uD800', '\uDC00x']])),
            checks, replaced.toString(), visited,
            new URLSearchParams('a=1').get('missing'), new URLSearchParams('a=1&a=2').getAll('a'),
            thrown(() => new URLSearchParams([['a']])),
            thrown(() => new URLSearchParams([1])),
            thrown(() => new URLSearchParams({ [Symbol('s')]: 'v' })),
            thrown(() => new URLSearchParams().forEach(1)),
            [...new URLSearchParams('a=1&b=2').values()],
        ]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            [
                ["a", "2"],
                ["a", "1"],
                ["b", "1"],
                ["b", "0"],
                ["\u{1F600}", "e"],
                ["\u{FFFD}", "f"]
            ],
            "a=2&a=1&b=1&b=0&%F0%9F%98%80=e&%EF%BF%BD=f",
            ["a", "n1", "n2"],
            [
                ["a", "b"],
                ["c", ""],
                ["", "d"],
                ["e", "f=g"],
                [" %zz", "A "]
            ],
            [["x", "1"], ["y", "2"]],
            [["a", "1"], ["b", "2"]],
            6,
            [["\u{FFFD}", "\u{FFFD}x"]],
            [true, false, true, 3, "a=2&b=3"],
            "a=x&b=2",
            [["x", "a", true, "self"], ["2", "b", true, "self"]],
            null,
            ["1", "2"],
            "TypeError: Each pair must have exactly two items",
            "TypeError: Each pair must be an iterable",
            "TypeError: cannot convert symbol to string",
            "TypeError: forEach requires a function",
            ["1", "2"]
        ])]
    );
    Ok(())
}

#[test]
fn text_encoder_and_decoder_handle_utf_8_and_its_labels() -> TestResult {
    let logged = logged(
        r"
        const encoder = new TextEncoder(), decoder = new TextDecoder();
        const bytes = (...values) => new Uint8Array(values);
        log([encoder.encoding, [...encoder.encode('a€😀')], [...encoder.encode('\uD800')],
            [...encoder.encode()], encoder.encode('x') instanceof Uint8Array]);
        const shared = new SharedArrayBuffer(2);
        new Uint8Array(shared).set([0x6f, 0x6b]);
        const buffer = bytes(0x68, 0x69, 0x21, 0x21).buffer;
        const detached = new ArrayBuffer(2), detachedView = new Uint8Array(detached);
        const detachedData = new DataView(detached);
        detached.transfer();
        log([
            [' UTF8\n', 'unicode-1-1-utf-8', 'x-Unicode20UTF8', undefined].map((label) => new TextDecoder(label).encoding),
            thrown(() => new TextDecoder('latin1')), thrown(() => new TextDecoder('utf-8 ')),
            [decoder.fatal, decoder.ignoreBOM, new TextDecoder('utf8', { fatal: 1, ignoreBOM: 'yes' }).fatal],
            decoder.decode(bytes(0xef, 0xbb, 0xbf, 0x41)),
            new TextDecoder('utf-8', { ignoreBOM: true }).decode(bytes(0xef, 0xbb, 0xbf, 0x41)),
            decoder.decode(bytes(0xef, 0xbb, 0xbf, 0xef, 0xbb, 0xbf, 0x41)),
            decoder.decode(bytes(0xe2, 0x82, 0x41)),
            thrown(() => new TextDecoder('utf-8', { fatal: true }).decode(bytes(0xc0, 0x80))),
            [decoder.decode(buffer), decoder.decode(new DataView(buffer, 1, 2)),
                decoder.decode(new Int16Array(buffer, 2, 1)), decoder.decode(new Uint8Array(buffer, 1, 2)),
                decoder.decode(shared), decoder.decode(), decoder.decode(new Uint8Array(0))],
            [decoder.decode(detached), decoder.decode(detachedView), decoder.decode(detachedData)],
            thrown(() => decoder.decode('abc')), thrown(() => decoder.decode({})),
            thrown(() => new TextDecoder('utf-8', 5)),
        ]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "utf-8",
                [97, 226, 130, 172, 240, 159, 152, 128],
                [239, 191, 189],
                [],
                true
            ]),
            json!([
                ["utf-8", "utf-8", "utf-8", "utf-8"],
                "RangeError: The encoding label is not supported: latin1",
                "RangeError: The encoding label is not supported: utf-8\u{a0}",
                [false, false, true],
                "A",
                "\u{FEFF}A",
                "\u{FEFF}A",
                "\u{FFFD}A",
                "TypeError: The encoded data was not valid utf-8",
                ["hi!!", "i!", "!!", "i!", "ok", "", ""],
                ["", "", ""],
                "TypeError: The input must be an ArrayBuffer, a SharedArrayBuffer or an ArrayBufferView",
                "TypeError: The input must be an ArrayBuffer, a SharedArrayBuffer or an ArrayBufferView",
                "TypeError: options must be an object"
            ])
        ]
    );
    Ok(())
}

/// The cases of the Web Platform Tests' `encoding/encodeInto.any.js`, with a fixed filler for
/// its random one, and `encoding/encodeInto-tail-unmodified.any.js`.
#[test]
fn encode_into_passes_the_web_platform_tests() -> TestResult {
    let logged = logged(
        r"
        const cases = [
            ['Hi', 0, 0, []],
            ['A', 10, 1, [0x41]],
            ['\u{1D306}', 4, 2, [0xF0, 0x9D, 0x8C, 0x86]],
            ['\u{1D306}A', 3, 0, []],
            ['\uD834A\uDF06A¥Hi', 10, 5, [0xEF, 0xBF, 0xBD, 0x41, 0xEF, 0xBF, 0xBD, 0x41, 0xC2, 0xA5]],
            ['A\uDF06', 4, 2, [0x41, 0xEF, 0xBF, 0xBD]],
            ['¥¥', 4, 2, [0xC2, 0xA5, 0xC2, 0xA5]],
        ];
        const encoder = new TextEncoder(), wrong = [];
        for (const [text, length, read, bytes] of cases)
            for (const [extra, offset] of [[0, 0], [10, 4]])
                for (const filler of [0, 0x80, 0xA7])
                    for (const type of [ArrayBuffer, SharedArrayBuffer]) {
                        const all = new Uint8Array(new type(length + extra)).fill(filler);
                        const expected = [...all];
                        expected.splice(offset, bytes.length, ...bytes);
                        const result = encoder.encodeInto(text, new Uint8Array(all.buffer, offset, length));
                        if (JSON.stringify([result, [...all]]) !==
                            JSON.stringify([{ read, written: bytes.length }, expected]))
                            wrong.push([text, length, offset, filler, type.name, result, [...all]]);
                    }
        log(wrong);
        const refused = [];
        for (const type of [DataView, Int8Array, Int16Array, Int32Array, Uint16Array, Uint32Array,
            Uint8ClampedArray, BigInt64Array, BigUint64Array, Float16Array, Float32Array, Float64Array])
            for (const buffer of [new ArrayBuffer(0), new SharedArrayBuffer(0)])
                refused.push(thrown(() => encoder.encodeInto('', new type(buffer))));
        for (const value of [new ArrayBuffer(10), new SharedArrayBuffer(10), [], null, undefined, 'x',
            new Proxy(new Uint8Array(4), {})])
            refused.push(thrown(() => encoder.encodeInto('', value)));
        log([refused.length, [...new Set(refused)]]);
        const detached = new Uint8Array(10);
        detached.buffer.transfer();
        log([encoder.encodeInto('', detached), encoder.encodeInto('test', detached)]);
        const decoder = new TextDecoder(), modified = [];
        for (const nonAscii of ['ä', '€'])
            for (let prefix = 0; prefix < 70; prefix++) {
                const source = 'a'.repeat(prefix) + nonAscii + 'b'.repeat(40);
                for (let length = 0; length <= source.length * 3; length++) {
                    const destination = new Uint8Array(length).fill(0x71);
                    const { read, written } = encoder.encodeInto(source, destination);
                    if (destination.subarray(written).some((byte) => byte !== 0x71) ||
                        decoder.decode(destination.subarray(0, written)) !== source.slice(0, read))
                        modified.push([nonAscii, prefix, length, read, written]);
                }
            }
        log(modified);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([]),
            json!([31, ["TypeError: The destination must be a Uint8Array"]]),
            json!([{"read": 0, "written": 0}, {"read": 0, "written": 0}]),
            json!([]),
        ]
    );
    Ok(())
}

#[test]
fn encode_into_writes_whole_characters_only_at_any_length() -> TestResult {
    let logged = logged(
        r"
        const encoder = new TextEncoder(), decoder = new TextDecoder(), wrong = [];
        // `start` letters `a` and then `text`, for `length` bytes: character by character.
        const same = (start, text, length) => {
            const letters = 'a'.repeat(start);
            let read = Math.min(start, length);
            const bytes = [];
            for (const character of text) {
                const next = encoder.encode(character);
                if (start + bytes.length + next.length > length) break;
                read += character.length;
                for (const byte of next) bytes.push(byte);
            }
            const written = Math.min(start, length) + bytes.length;
            // One byte more than it may use, to see that it stays as it was.
            const all = new Uint8Array(length + 1).fill(0xFF);
            const result = encoder.encodeInto(letters + text, all.subarray(0, length));
            while (start + bytes.length <= length) bytes.push(0xFF);
            if (result.read !== read || result.written !== written || all[length] !== 0xFF ||
                decoder.decode(all.subarray(0, Math.min(start, length))) !== letters.slice(0, length) ||
                !bytes.every((byte, index) => byte === all[start + index]))
                wrong.push([start, text, length, result, read, written]);
        };
        const mixed = 'a\uFEFFé\uD83D€😀\uDE00\uD83D😀\uDE00😀z\uD83D';
        for (let length = 0; length <= encoder.encode(mixed).length + 1; length++) same(0, mixed, length);
        // Around the length of the pieces a long text is written in.
        const piece = 65536;
        for (const start of [piece - 2, piece - 1, piece])
            for (const text of ['😀b', '\uD83Db', '\uD83D', '\uDE00b', '€b'])
                for (const room of [-1, 0, 1, 2, 3, 4, 5, 6])
                    same(start, text, start + room);
        log(wrong);
        // Longer than what one call of the native encoder takes, and much longer than the room.
        const long = 17 * 1024 * 1024, text = 'é'.repeat(long);
        log([encoder.encodeInto('a'.repeat(long), new Uint8Array(long)),
            encoder.encodeInto(text, new Uint8Array(5))]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([]),
            json!([{"read": 17_825_792, "written": 17_825_792}, {"read": 2, "written": 4}]),
        ]
    );
    Ok(())
}

#[test]
fn encode_into_converts_its_source_before_it_looks_at_the_destination() -> TestResult {
    let logged = logged(
        r"
        const encoder = new TextEncoder(), taken = new Uint8Array(4);
        class Mine extends Uint8Array {}
        const mine = new Mine(3);
        const result = encoder.encodeInto(12, mine);
        log([
            thrown(() => encoder.encodeInto()), thrown(() => encoder.encodeInto('a')),
            thrown(() => encoder.encodeInto(Symbol(), 1)),
            thrown(() => encoder.encodeInto({ toString() { throw new RangeError('first'); } }, 1)),
            thrown(() => TextEncoder.prototype.encodeInto.call({}, 'a', taken)),
            encoder.encodeInto({ toString() { taken.buffer.transfer(); return 'ab'; } }, taken),
            [result, [...mine]],
            [Object.getPrototypeOf(result) === Object.prototype, Object.keys(result)],
        ]);
        ",
    )?;
    let values = logged[0].as_array().ok_or("expected an array")?;
    assert_eq!(
        values[0],
        "TypeError: encodeInto requires 2 arguments, but only 0 present"
    );
    assert_eq!(
        values[1],
        "TypeError: encodeInto requires 2 arguments, but only 1 present"
    );
    assert_eq!(values[2], "TypeError: cannot convert symbol to string");
    assert_eq!(values[3], "RangeError: first");
    assert!(
        values[4]
            .as_str()
            .is_some_and(|text| text.starts_with("TypeError: ")),
        "{}",
        values[4]
    );
    assert_eq!(
        values[5..],
        [
            json!({"read": 0, "written": 0}),
            json!([{"read": 2, "written": 2}, [0x31, 0x32, 0]]),
            json!([true, ["read", "written"]]),
        ]
    );
    Ok(())
}

#[test]
fn streaming_decodes_sequences_split_across_chunks() -> TestResult {
    let logged = logged(
        r"
        const bytes = (values) => new Uint8Array(values);
        // Valid 2-, 3- and 4-byte sequences, a mix, then malformed input and BOMs.
        const samples = [[0xc3, 0xa9], [0xe2, 0x82, 0xac], [0xf0, 0x9f, 0x98, 0x80],
            [0x41, 0xe2, 0x82, 0xac, 0x42, 0xf0, 0x9f, 0x98, 0x80, 0xc3, 0xa9],
            [0xe2, 0x82], [0xf0, 0x9f, 0x41], [0xed, 0xa0, 0x80], [0xc0, 0x80],
            [0xf4, 0x90, 0x80, 0x80], [0xe2, 0x82, 0xac, 0x80], [0xe0, 0x80, 0x41],
            [0xf0, 0x90, 0x80], [0xef, 0xbb, 0xbf, 0x41], [0xef, 0xbb, 0xbf, 0xef, 0xbb, 0xbf]];
        const differences = [];
        for (const sample of samples) {
            const whole = new TextDecoder().decode(bytes(sample));
            for (let cut = 0; cut <= sample.length; cut++) {
                const decoder = new TextDecoder();
                const text = decoder.decode(bytes(sample.slice(0, cut)), { stream: true }) +
                    decoder.decode(bytes(sample.slice(cut)));
                if (text !== whole) differences.push([sample, cut, text, whole]);
            }
            const decoder = new TextDecoder();
            let text = '';
            for (const byte of sample) text += decoder.decode(bytes([byte]), { stream: true });
            text += decoder.decode();
            if (text !== whole) differences.push([sample, 'byte by byte', text, whole]);
        }
        log(differences);
        const chunks = (decoder, list) => list.map(([values, stream]) => {
            try { return decoder.decode(bytes(values), { stream }); }
            catch (error) { return `${error.name}: ${error.message}`; }
        });
        log([
            chunks(new TextDecoder(), [[[0xf0], true], [[0x9f, 0x98], true], [[0x80, 0xc3], true], [[0xa9], false]]),
            chunks(new TextDecoder(), [[[0xef], true], [[], false], [[0xef, 0xbb, 0xbf, 0x41], false]]),
            chunks(new TextDecoder(), [[[0xef], true], [[0xbb, 0xbf, 0x41], true], [[0xef, 0xbb, 0xbf], false]]),
            chunks(new TextDecoder('utf-8', { fatal: true }), [[[0xe2, 0x82], true], [[0xac], false]]),
            chunks(new TextDecoder('utf-8', { fatal: true }), [[[0xe2, 0x82], true], [[], false], [[0x41], false]]),
            chunks(new TextDecoder('utf-8', { fatal: true }), [[[0xe2, 0x41], true], [[0x41], true]]),
            chunks(new TextDecoder('utf-8', { fatal: true }), [[[0xe0, 0x80], true], [[0x41], false]]),
        ]);
        ",
    )?;
    let malformed = "TypeError: The encoded data was not valid utf-8";
    assert_eq!(
        logged,
        [
            json!([]),
            json!([
                ["", "", "\u{1F600}", "\u{e9}"],
                ["", "\u{FFFD}", "A"],
                ["", "A", "\u{FEFF}"],
                ["", "\u{20ac}"],
                ["", malformed, "A"],
                [malformed, "A"],
                [malformed, "A"]
            ])
        ]
    );
    Ok(())
}

#[test]
fn abort_signal_timeout_fires_on_the_scheduler() -> TestResult {
    let logged = logged(
        r"
        const signal = AbortSignal.timeout(50);
        signal.addEventListener('abort', (event) => log(['abort', performance.now(),
            signal.reason.name, signal.reason.message, signal.reason instanceof DOMException,
            event.isTrusted]));
        setTimeout(() => log(['before', performance.now(), signal.aborted]), 49);
        AbortSignal.timeout(1.9).onabort = () => log(['fraction', performance.now()]);
        AbortSignal.any([new AbortController().signal, AbortSignal.timeout(10)]).onabort =
            function () { log(['any', performance.now(), this.reason.name]); };
        log(['start', signal.aborted, signal.reason === undefined]);
        log([thrown(() => AbortSignal.timeout(NaN)), thrown(() => AbortSignal.timeout(-1)),
            thrown(() => AbortSignal.timeout(Infinity)), thrown(() => AbortSignal.timeout()),
            thrown(() => AbortSignal.timeout(2 ** 53)), thrown(() => AbortSignal.timeout(1n))]);
        ",
    )?;
    let finite = "TypeError: The timeout must be a finite number";
    let range = "TypeError: The timeout is out of range";
    assert_eq!(
        logged,
        [
            json!(["start", false, true]),
            json!([
                finite,
                range,
                finite,
                "TypeError: AbortSignal.timeout requires 1 argument, but only 0 present",
                range,
                "TypeError: bigint argument with unary +"
            ]),
            json!(["fraction", 1]),
            json!(["any", 10, "TimeoutError"]),
            json!(["before", 49, false]),
            json!(["abort", 50, "TimeoutError", "signal timed out", true, true])
        ]
    );
    Ok(())
}

#[test]
fn abort_runs_listeners_once_in_order_with_its_reason() -> TestResult {
    let logged = logged(
        r"
        const events = [];
        const controller = new AbortController(), signal = controller.signal;
        const once = () => events.push('once');
        signal.addEventListener('abort', once, { once: true });
        signal.addEventListener('abort', once);
        const removed = () => events.push('removed');
        signal.addEventListener('abort', removed);
        signal.removeEventListener('abort', removed);
        const captured = () => events.push('capture');
        signal.addEventListener('abort', captured, true);
        signal.addEventListener('abort', captured, { capture: false });
        const handler = { handleEvent(event) { events.push(['handleEvent', this === handler, event.type]); } };
        signal.addEventListener('abort', handler);
        signal.onabort = () => events.push('replaced');
        signal.addEventListener('abort', () => events.push('last'));
        let seen;
        signal.onabort = (event) => {
            seen = event;
            events.push(['onabort', event.target === signal, event.currentTarget === signal,
                event.eventPhase, event.isTrusted, event.cancelable, signal.aborted,
                event.composedPath().length]);
        };
        const owner = new AbortController();
        signal.addEventListener('abort', () => events.push('owned'), { signal: owner.signal });
        signal.addEventListener('abort', () => events.push('pre-aborted'), { signal: AbortSignal.abort() });
        owner.abort();
        controller.abort();
        controller.abort('again');
        const cleared = new AbortController(), cleared_events = [];
        cleared.signal.onabort = () => cleared_events.push('handler');
        cleared.signal.onabort = null;
        cleared.signal.onabort = 5;
        cleared.abort();
        log([events, signal.aborted, signal.reason instanceof DOMException, signal.reason.name,
            signal.reason.message, thrown(() => signal.throwIfAborted()),
            [seen.eventPhase, seen.currentTarget, seen.target === signal, seen.composedPath().length],
            cleared_events, cleared.signal.onabort, AbortSignal.abort('why').reason,
            thrown(() => AbortSignal.abort({ name: 'Custom', message: 'reason' }).throwIfAborted()),
            new AbortController().signal.reason, thrown(() => new AbortController().signal.throwIfAborted())]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            [
                "capture",
                "once",
                "capture",
                ["handleEvent", true, "abort"],
                ["onabort", true, true, 2, true, false, true, 1],
                "last"
            ],
            true,
            true,
            "AbortError",
            "signal is aborted without reason",
            "AbortError: signal is aborted without reason",
            [0, null, true, 0],
            [],
            null,
            "why",
            "Custom: reason",
            null,
            "returned"
        ])]
    );
    Ok(())
}

#[test]
fn event_targets_dispatch_as_the_dom_does_at_a_target() -> TestResult {
    let logged = logged(
        r"
        const target = new EventTarget(), calls = [];
        const event = new Event('ping', { cancelable: true, bubbles: 1 });
        let inner;
        target.addEventListener('ping', (e) => { e.preventDefault(); inner = thrown(() => target.dispatchEvent(e)); calls.push('first'); });
        target.addEventListener('ping', (e) => { calls.push(['second', e.defaultPrevented, e.isTrusted]); e.stopImmediatePropagation(); });
        target.addEventListener('ping', () => calls.push('stopped'));
        const result = target.dispatchEvent(event);
        const passive = new EventTarget(), passiveEvent = new Event('p', { cancelable: true });
        passive.addEventListener('p', (e) => e.preventDefault(), { passive: true });
        const capture = new EventTarget(), captureCalls = [];
        capture.addEventListener('c', (e) => { captureCalls.push('capture'); e.stopPropagation(); }, true);
        capture.addEventListener('c', () => captureCalls.push('bubble'));
        capture.dispatchEvent(new Event('c'));
        const returned = new Event('r', { cancelable: true });
        returned.returnValue = false;
        log([result, inner, calls, event.defaultPrevented, event.bubbles, event.composed,
            event.eventPhase, event.target === target, passive.dispatchEvent(passiveEvent),
            passiveEvent.defaultPrevented, captureCalls, returned.defaultPrevented,
            thrown(() => target.dispatchEvent({})), thrown(() => new Event('x', 5)),
            thrown(() => target.addEventListener('x', 5)),
            thrown(() => target.addEventListener('x', () => {}, { signal: {} })),
            new Event('x').timeStamp, Event.AT_TARGET, new Event('x').NONE]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            false,
            "InvalidStateError: The event is already being dispatched.",
            ["first", ["second", true, false]],
            true,
            true,
            false,
            0,
            true,
            true,
            false,
            ["capture"],
            true,
            "TypeError: dispatchEvent requires an Event",
            "TypeError: eventInitDict must be an object",
            "TypeError: The listener must be an object or a function",
            "TypeError: signal must be an AbortSignal",
            0,
            2,
            0
        ])]
    );
    Ok(())
}

#[test]
fn any_signals_follow_their_sources_and_abort_after_them() -> TestResult {
    let logged = logged(
        r"
        const first = new AbortController(), second = new AbortController(), order = [];
        const any = AbortSignal.any([first.signal, second.signal]);
        const nested = AbortSignal.any([any, first.signal, first.signal]);
        const reason = { why: 'first' };
        first.signal.addEventListener('abort', () => order.push(['source', any.aborted, nested.aborted, any.reason === reason]));
        any.addEventListener('abort', () => order.push(['any', any.reason === reason]));
        nested.addEventListener('abort', () => order.push(['nested', nested.reason === reason]));
        first.abort(reason);
        second.abort('second');
        const left = new AbortController(), right = new AbortController();
        const flattened = AbortSignal.any([AbortSignal.any([left.signal, right.signal])]);
        right.abort('right');
        const pre = AbortSignal.any([new AbortController().signal, AbortSignal.abort('done')]);
        log([order, any.reason === reason, flattened.aborted, flattened.reason, pre.aborted,
            pre.reason, AbortSignal.any([]).aborted, AbortSignal.any(new Set()).aborted,
            thrown(() => AbortSignal.any([1])), thrown(() => AbortSignal.any()),
            thrown(() => AbortSignal.any('abc'))]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            [
                ["source", true, true, true],
                ["any", true],
                ["nested", true]
            ],
            true,
            true,
            "right",
            true,
            "done",
            false,
            false,
            "TypeError: AbortSignal.any accepts only AbortSignals",
            "TypeError: AbortSignal.any requires 1 argument, but only 0 present",
            "TypeError: AbortSignal.any requires an iterable"
        ])]
    );
    Ok(())
}

#[test]
fn a_dropped_any_signal_is_kept_while_it_has_listeners_and_only_then() -> TestResult {
    let logged = logged(
        r"
        const controller = new AbortController();
        let fired = 0, weak;
        (() => { AbortSignal.any([controller.signal]).addEventListener('abort', () => { fired++; }); })();
        (() => { AbortSignal.any([controller.signal]).onabort = () => { fired++; }; })();
        (() => { weak = new WeakRef(AbortSignal.any([controller.signal])); })();
        setTimeout(() => {
            const collected = weak.deref() === undefined;
            controller.abort();
            log([fired, collected]);
        }, 0);
        ",
    )?;
    assert_eq!(logged, [json!([2, true])]);
    Ok(())
}

#[test]
fn a_throwing_listener_is_reported_and_the_others_still_run() -> TestResult {
    let outputs = manual(
        r"
        const controller = new AbortController();
        controller.signal.addEventListener('abort', () => { throw new Error('listener failed'); });
        controller.signal.addEventListener('abort', () => console.log('second'));
        controller.abort();
        console.log('after', controller.signal.aborted);
        ",
        vec![],
    )?;
    assert_eq!(console_text(&outputs), ["second", "after true"]);
    let exceptions: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Exception {
                name,
                message,
                rejection,
                ..
            } => Some((name.as_deref(), message.as_str(), *rejection)),
            _ => None,
        })
        .collect();
    assert_eq!(exceptions, [(Some("Error"), "listener failed", false)]);
    Ok(())
}

#[test]
fn patched_prototypes_and_replaced_globals_do_not_change_the_web_globals() -> TestResult {
    let logged = logged(
        r"
        const poison = () => { throw new Error('poisoned'); };
        const typed = Object.getPrototypeOf(Uint8Array.prototype);
        const assigned = [
            [Function.prototype, ['call', 'apply', 'bind']],
            [Array.prototype, ['push', 'sort', 'slice', 'splice', 'map', 'includes', 'indexOf', Symbol.iterator]],
            [String.prototype, ['toWellFormed', 'slice', 'charCodeAt', 'toLowerCase']],
            [WeakRef.prototype, ['deref']], [Reflect, ['apply', 'ownKeys']],
            [Object, ['defineProperty', 'getPrototypeOf', 'getOwnPropertyDescriptor']],
            [ArrayBuffer, ['isView']], [Math, ['max', 'min']], [Number, ['isNaN']],
            [typed, ['set', 'subarray', 'slice']], [performance, ['now']],
            [globalThis, ['setTimeout', 'queueMicrotask', 'DOMException', 'URLSearchParams', 'Event', 'EventTarget', 'WeakRef', 'Uint8Array']],
        ];
        // Absent dictionaries must not read these from Object.prototype.
        const getters = [[typed, ['buffer', 'byteOffset', 'byteLength', 'length', Symbol.toStringTag]],
            [DataView.prototype, ['buffer', 'byteOffset', 'byteLength']], [ArrayBuffer.prototype, ['byteLength']],
            [Object.prototype, ['bubbles', 'cancelable', 'composed', 'fatal', 'ignoreBOM', 'stream', 'read', 'written']]];
        const SavedEvent = Event, SavedTarget = EventTarget, Uint8Typed = Uint8Array;
        const define = Reflect.defineProperty, signals = new Set();
        const bufferOf = Function.prototype.call.bind(Object.getOwnPropertyDescriptor(typed, 'buffer').get);
        // Index loops only from here: the array iterator is one of the poisoned members.
        for (let row = 0; row < getters.length; row++)
            for (let index = 0; index < getters[row][1].length; index++)
                define(getters[row][0], getters[row][1][index], { get: poison, configurable: true });
        for (let row = 0; row < assigned.length; row++)
            for (let index = 0; index < assigned[row][1].length; index++)
                assigned[row][0][assigned[row][1][index]] = poison;
        const url = new URL('https://a/p?b=2&a=1');
        url.searchParams.append('c', '3');
        url.searchParams.sort();
        const iterator = url.searchParams.keys();
        const keys = [iterator.next().value, iterator.next().value, iterator.next().value];
        url.searchParams.delete('b');
        const controller = new AbortController();
        signals.add(controller.signal);
        const any = AbortSignal.any(signals);
        let order = '';
        any.addEventListener('abort', () => { order += 'any'; }, { once: true, signal: new AbortController().signal });
        controller.signal.onabort = () => { order += 'source,'; };
        controller.abort();
        const timeout = AbortSignal.timeout(5);
        timeout.onabort = () => log(['timeout', timeout.reason.name]);
        const encoded = new TextEncoder().encode('é€😀');
        const room = new Uint8Typed(8), into = new TextEncoder().encodeInto('é€😀', room);
        const decoder = new TextDecoder();
        let text = '';
        for (let index = 0; index < 9; index++)
            text += decoder.decode(new DataView(bufferOf(encoded), index, 1), { stream: true });
        text += decoder.decode();
        const target = new SavedTarget(), ping = new SavedEvent('ping');
        target.addEventListener('ping', () => { order += ',ping'; });
        target.dispatchEvent(ping);
        log([url.href, keys, order, any.reason.name, text, thrown(() => new AbortSignal()),
            ping.bubbles || ping.cancelable || ping.composed, into.read, into.written, room[4], room[5]]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "https://a/p?a=1&c=3",
                ["a", "b", "c"],
                "source,any,ping",
                "AbortError",
                "é€😀",
                "TypeError: Illegal constructor",
                false,
                2,
                5,
                0xAC,
                0
            ]),
            json!(["timeout", "TimeoutError"])
        ]
    );
    Ok(())
}

#[test]
fn a_patched_string_concat_changes_no_conversion_and_no_message() -> TestResult {
    // The engine joins a template literal by calling `String.prototype.concat`, so the web
    // files have none, and this bundle uses `+` once it has patched it.
    let logged = logged(
        r"
        const message = (f) => {
            try { f(); return 'returned'; }
            catch (error) { return error.name + ': ' + error.message; }
        };
        const headers = new Headers([['a', '1'], ['a', '2'], ['b', '3']]);
        const probes = [
            () => new TextDecoder().decode(new TextEncoder().encode('é€')),
            () => JSON.stringify(new TextEncoder().encodeInto('é€', new Uint8Array(4))),
            () => message(() => new TextEncoder().encodeInto('a')),
            () => new URL('b?c=d', 'https://a/').href,
            () => new URLSearchParams('q=1').get('q'),
            () => new DOMException('text', 'AbortError').message,
            () => new Event('ping').type,
            () => headers.get('a') + '|' + [...headers].length,
            () => new Response('x', { statusText: 'fine' }).statusText,
            () => message(() => new Event()),
            () => message(() => headers.append('a')),
            () => message(() => new Event('a', 1)),
            () => message(() => new Event(Symbol())),
            () => message(() => new TextDecoder('latin1')),
            () => message(() => headers.append('a', 'x€')),
            () => message(() => headers.append('a b', '')),
            () => message(() => new Request('https://a/', { method: 'a b' })),
            () => message(() => new Request('https://a/', { method: 'TRACE' })),
            () => message(() => new Request('https://a/', { redirect: 'never' })),
            () => message(() => new Response('x', { status: 204 })),
            () => message(() => new ReadableStream({ type: 'bytes' })),
            () => message(() => new ReadableStream().getReader({ mode: 'byob' })),
            () => message(() => new ReadableStream().getReader(1)),
            () => message(() => new ReadableStream({ pull: 1 })),
        ];
        const run = () => probes.map((probe) => probe());
        const before = run();
        String.prototype.concat = () => { throw new Error('poisoned'); };
        const thrownAt = run().findIndex((text, index) => text !== before[index]);
        // One that returns is worse than one that throws: nothing reports it.
        String.prototype.concat = () => 'changed';
        log([before, thrownAt, run().findIndex((text, index) => text !== before[index])]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            [
                "é€",
                "{\"read\":1,\"written\":2}",
                "TypeError: encodeInto requires 2 arguments, but only 1 present",
                "https://a/b?c=d",
                "1",
                "text",
                "ping",
                "1, 2|2",
                "fine",
                "TypeError: Event requires 1 argument, but only 0 present",
                "TypeError: append requires 2 arguments, but only 1 present",
                "TypeError: eventInitDict must be an object",
                "TypeError: cannot convert symbol to string",
                "RangeError: The encoding label is not supported: latin1",
                "TypeError: Cannot convert to a ByteString: the character at 1 is above U+00FF",
                "TypeError: Invalid header name: \"a b\"",
                "TypeError: Invalid method: \"a b\"",
                "TypeError: The method \"TRACE\" is not allowed",
                "TypeError: Invalid redirect mode: \"never\"",
                "TypeError: A response with status 204 cannot have a body",
                "TypeError: An underlying source of type \"bytes\" is not supported",
                "TypeError: A reader of mode \"byob\" is not supported",
                "TypeError: options must be an object",
                "TypeError: pull must be a function"
            ],
            -1,
            -1
        ])]
    );
    Ok(())
}

#[test]
fn accessors_named_like_a_descriptors_members_change_no_web_global() -> TestResult {
    // A descriptor with a prototype would find these `get` and `set` there, and one that has
    // both a `get` and a `value` is refused.
    let logged = logged(
        r"
        for (const name of ['get', 'set'])
            Reflect.defineProperty(Object.prototype, name,
                { __proto__: null, get: () => { throw new Error('poisoned'); }, configurable: true });
        const order = [], target = new EventTarget(), controller = new AbortController();
        target.addEventListener('ping', () => order.push('ping'), { signal: controller.signal });
        target.dispatchEvent(new Event('ping'));
        const any = AbortSignal.any([controller.signal]);
        any.onabort = () => order.push('any');
        controller.abort();
        target.dispatchEvent(new Event('ping'));
        const decoder = new TextDecoder(), bytes = new TextEncoder().encode('é€😀');
        let text = '';
        for (const byte of bytes) text += decoder.decode(new Uint8Array([byte]), { stream: true });
        text += decoder.decode();
        const url = new URL('https://a/?b=2&a=1');
        url.searchParams.append('c', '3');
        url.searchParams.sort();
        const headers = new Headers({ b: '2', a: '1' });
        headers.append('a', '3');
        log([order, text, url.href, [...url.searchParams].length, [...headers]]);
        ",
    )?;
    assert_eq!(
        logged,
        [json!([
            ["ping", "any"],
            "é€😀",
            "https://a/?a=1&b=2&c=3",
            3,
            [["a", "1, 3"], ["b", "2"]]
        ])]
    );
    Ok(())
}

#[test]
fn a_replaced_global_lasts_only_until_the_next_session() -> TestResult {
    let first = logged(
        r"
        globalThis.URL = function Fake() {};
        TextDecoder.prototype.decode = () => 'patched';
        delete globalThis.AbortController;
        log([URL.name, typeof URL.canParse, new TextDecoder().decode(), typeof AbortController]);
        ",
    )?;
    let second = logged(
        r"log([URL.name, typeof URL.canParse, new TextDecoder().decode(new Uint8Array([65])),
            typeof AbortController]);",
    )?;
    assert_eq!(
        first,
        [json!(["Fake", "undefined", "patched", "undefined"])]
    );
    assert_eq!(second, [json!(["URL", "function", "A", "function"])]);
    Ok(())
}
