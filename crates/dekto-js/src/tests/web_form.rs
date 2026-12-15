//! `FormData` as `web/blob.js` defines it, and the bodies that a Blob and a form make, run as
//! whole bundles on the virtual clock. The expected values are the `XMLHttpRequest`, HTML and
//! Fetch standards'. The boundary of a form comes from a source of known bytes.

use super::web_fetch::{fetched, ok};
use super::web_globals::{global, logged, shapes, tag};
use super::web_random::{counting, failing, logged_from};
use super::web_streams::POISON;
use super::*;
use serde_json::{Value as Json, json};

/// What every form is divided by when its random bytes come from [`counting`].
const BOUNDARY: &str = "----dekto-01020304-0506-4708-890a-0b0c0d0e0f10";

/// `sent(body)` resolves to the Content-Type and the text of a response made from `body`,
/// with `#` for [`BOUNDARY`], and `code(attempt)` is the message and code of what it throws.
const SENT: &str = r"
    const sent = async (body) => {
        const response = new Response(body), type = response.headers.get('content-type');
        const divide = (text) => text.replaceAll('----dekto-01020304-0506-4708-890a-0b0c0d0e0f10', '#');
        return [type === null ? null : divide(type), divide(await response.text())];
    };
    const code = (attempt) => {
        try { return attempt(); }
        catch (error) { return `${error.name}: ${error.message} [${error.code}]`; }
    };
    const settled = (promise) => promise.then(() => 'resolved',
        (error) => `${error.name}: ${error.message} [${error.code}]`);
";

/// Runs the async function body `body` after [`SENT`] with [`counting`] for random bytes, and
/// returns what it logged.
fn formed(body: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    logged_from(
        counting,
        &format!(
            r"{SENT}
            (async () => {{ {body} }})().catch((error) => log(['failed', String(error), error.stack]));"
        ),
    )
}

#[test]
fn form_data_has_the_standard_shape_and_takes_no_argument() -> TestResult {
    // The comma expression reads one first, which loads the file.
    let shapes = shapes("(FormData, ['FormData'])")?;
    assert_eq!(
        shapes["FormData"],
        json!({
            "property": global(), "name": "FormData", "length": 0, "tag": tag("FormData"),
            "members": {
                "append": 2, "delete": 1, "get": 1, "getAll": 1, "has": 1, "set": 2,
                "forEach": 1, "entries": 0, "keys": 0, "values": 0,
            },
            "statics": {}, "enumerable": [],
        })
    );
    let logged = formed(
        r"
        log([() => new FormData({}), () => new FormData(null), () => new FormData(undefined, {}),
            () => new FormData(undefined, undefined), () => new FormData(undefined, null), () => FormData()].map(thrown));
        const form = new FormData(), iterator = form.entries(), prototype = Object.getPrototypeOf(iterator);
        log([form[Symbol.iterator] === form.entries, String(iterator), iterator[Symbol.iterator]() === iterator,
            Object.getPrototypeOf(prototype) === Object.getPrototypeOf(Object.getPrototypeOf([].values())),
            Object.hasOwn(prototype, 'constructor'), Reflect.ownKeys(form)]);
        log([() => form.append('a'), () => form.set('a'), () => form.delete(), () => form.get(), () => form.getAll(),
            () => form.has(), () => form.forEach(), () => form.forEach({}), () => FormData.prototype.has.call({}, 'a'),
            () => prototype.next.call({}), () => form.append(Symbol(), 'a')].map((attempt) => thrown(attempt).split(':')[0]));
        ",
    )?;
    let arguments = "TypeError: FormData takes no arguments: there are no HTML forms";
    assert_eq!(
        logged,
        [
            json!([
                arguments,
                arguments,
                arguments,
                "returned",
                "returned",
                "TypeError: class constructors must be invoked with 'new'"
            ]),
            json!([true, "[object FormData Iterator]", true, true, false, []]),
            json!(vec!["TypeError"; 11]),
        ]
    );
    Ok(())
}

#[test]
fn entries_are_kept_in_order_and_set_replaces_the_first_of_its_name() -> TestResult {
    let logged = formed(
        r"
        const form = new FormData();
        for (const [name, value] of [['a', 1], ['b', 'two'], ['a', null], ['c', undefined], ['a', {}], ['\ud800', '\udc00']])
            form.append(name, value);
        log([...form]);
        log([form.get('a'), form.getAll('a'), form.has('b'), form.has('x'), form.get('x'), form.getAll('x'), form.get('�')]);
        form.set('a', 'new');
        form.set('d', 'last');
        log([...form]);
        form.delete('a');
        form.delete('x');
        log([[...form.keys()], [...form.values()]]);
        form.set('b', 'again');
        const seen = [], self = {};
        form.forEach(function (value, name, given) { seen.push([value, name, given === form, this === self]); }, self);
        log(seen);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!([
                ["a", "1"],
                ["b", "two"],
                ["a", "null"],
                ["c", "undefined"],
                ["a", "[object Object]"],
                ["\u{fffd}", "\u{fffd}"]
            ]),
            json!([
                "1",
                ["1", "null", "[object Object]"],
                true,
                false,
                null,
                [],
                "\u{fffd}"
            ]),
            json!([
                ["a", "new"],
                ["b", "two"],
                ["c", "undefined"],
                ["\u{fffd}", "\u{fffd}"],
                ["d", "last"]
            ]),
            json!([
                ["b", "c", "\u{fffd}", "d"],
                ["two", "undefined", "\u{fffd}", "last"]
            ]),
            json!([
                ["again", "b", true, true],
                ["undefined", "c", true, true],
                ["\u{fffd}", "\u{fffd}", true, true],
                ["last", "d", true, true]
            ]),
        ]
    );
    Ok(())
}

#[test]
fn a_blob_becomes_a_file_and_only_a_blob_takes_a_file_name() -> TestResult {
    let logged = formed(
        r"
        const form = new FormData(), blob = new Blob(['x'], { type: 'a/b' });
        const file = new File(['yy'], 'own.txt', { type: 'c/d', lastModified: 7 });
        const before = Date.now();
        form.append('f', blob);
        form.append('f', blob, 'given\ud800');
        form.append('f', file);
        form.append('f', file, 'other.txt');
        form.append('f', blob, undefined);
        form.append('f', blob, null);
        const files = form.getAll('f');
        log(files.map((value) => [value instanceof File, value.name, value.type, value.size]));
        log([files[0].lastModified >= before, files[0] === blob, files[2] === file, files[3] === file, files[3].lastModified,
            form.get('f') === form.get('f'), await files[3].text()]);
        form.set('f', file, 'set.txt');
        log([form.getAll('f').length, form.get('f').name, file.name]);
        log([() => form.append('f', 'text', 'name'), () => form.append('f', {}, undefined), () => form.set('f', 1, 'name'),
            () => form.append('f', blob, Symbol())].map(thrown));
        log([...form.keys()]);
        // An object that only looks like a Blob is text.
        form.set('f', { [Symbol.toStringTag]: 'Blob', size: 1 });
        form.append('f', Object.create(blob));
        log(form.getAll('f'));
        ",
    )?;
    let refused = "TypeError: Only a Blob can be given with a file name";
    assert_eq!(
        logged,
        [
            json!([
                [true, "blob", "a/b", 1],
                [true, "given\u{fffd}", "a/b", 1],
                [true, "own.txt", "c/d", 2],
                [true, "other.txt", "c/d", 2],
                [true, "blob", "a/b", 1],
                [true, "null", "a/b", 1]
            ]),
            json!([true, false, true, false, 7, true, "yy"]),
            json!([1, "set.txt", "own.txt"]),
            json!([
                refused,
                refused,
                refused,
                "TypeError: cannot convert symbol to string"
            ]),
            json!(["f"]),
            json!(["[object Blob]", "[object Blob]"]),
        ]
    );
    Ok(())
}

#[test]
fn iteration_is_live_and_a_call_back_into_the_form_changes_nothing_else() -> TestResult {
    let logged = formed(
        r"
        const form = new FormData();
        form.append('a', '1');
        form.append('b', '2');
        const seen = [];
        for (const [name] of form) {
            seen.push(name);
            if (name === 'a') { form.delete('a'); form.append('c', '3'); form.append('d', '4'); }
        }
        // 'b' moved to the place that was already read.
        log(seen);
        form.forEach((_, name) => { seen.push(name); form.delete(name); });
        log([seen.slice(3), [...form.keys()]]);

        // A `toString` that changes the form runs before the form is looked at.
        const back = new FormData();
        const during = (step, value) => ({ toString() { step(); return value; } });
        back.append(during(() => back.append('first', 'x'), 'n'), during(() => back.append('second', 'y'), 'v'));
        log([...back]);
        back.set('first', during(() => { back.delete('first'); back.delete('second'); }, 'late'));
        back.delete(during(() => back.append('n', 'again'), 'n'));
        log([...back]);
        log([back.has(during(() => back.delete('first'), 'first')), [...back]]);
        const iterator = back.keys();
        log([iterator.next(), (back.append('z', ''), iterator.next()).done]);
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["a", "c", "d"]),
            json!([["b", "d"], ["c"]]),
            json!([["first", "x"], ["second", "y"], ["n", "v"]]),
            json!([["first", "late"]]),
            json!([false, []]),
            json!([{"done": true}, false]),
        ]
    );
    Ok(())
}

#[test]
fn a_form_is_sent_as_the_standard_encodes_it() -> TestResult {
    let logged = formed(
        r#"
        const form = new FormData();
        form.append('text', 'hé');
        form.append('file', new File([new Uint8Array([0xe2, 0x82, 0xac])], 'pé.txt', { type: 'text/x' }));
        form.append('empty', new Blob([]));
        form.append('', '');
        log(await sent(form));
        log(await sent(new FormData()));
        // The line ends of names and texts become CR LF, those of a file name and a file do not.
        const ends = new FormData();
        ends.append('a\nb\rc\r\nd\n\r"', '\nx\r\r\ny\n');
        ends.append('f\n', new Blob(['1\n2\r']), 'a\nb\rc\r\n"%22\\;');
        log(await sent(ends));
        "#,
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "multipart/form-data; boundary=#",
                "--#\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nh\u{e9}\r\n\
                 --#\r\nContent-Disposition: form-data; name=\"file\"; filename=\"p\u{e9}.txt\"\r\n\
                 Content-Type: text/x\r\n\r\n\u{20ac}\r\n\
                 --#\r\nContent-Disposition: form-data; name=\"empty\"; filename=\"blob\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n\r\n\
                 --#\r\nContent-Disposition: form-data; name=\"\"\r\n\r\n\r\n--#--\r\n"
            ]),
            json!(["multipart/form-data; boundary=#", "--#--\r\n"]),
            json!([
                "multipart/form-data; boundary=#",
                "--#\r\nContent-Disposition: form-data; name=\"a%0D%0Ab%0D%0Ac%0D%0Ad%0D%0A%0D%0A%22\"\r\n\r\n\
                 \r\nx\r\n\r\ny\r\n\r\n\
                 --#\r\nContent-Disposition: form-data; name=\"f%0D%0A\"; \
                 filename=\"a%0Ab%0Dc%0D%0A%22%22\\;\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n1\n2\r\r\n--#--\r\n"
            ]),
        ]
    );
    Ok(())
}

#[test]
fn no_name_file_name_or_type_can_end_a_header_line_or_forge_a_part() -> TestResult {
    let logged = formed(
        r#"
        const evil = '"\r\nX-Evil: 1\r\n\r\n--#\r\nContent-Disposition: form-data; name="forged"\r\n\r\nvalue';
        const form = new FormData();
        form.append(evil, 'a');
        form.append(evil, new Blob(['b'], { type: 'text/plain\r\nX-Evil: 1' }), evil);
        form.append('c', new File([], evil, { type: 'a/b\nX-Evil: 1' }));
        const [, text] = await sent(form);
        const lines = text.split('\r\n');
        log([lines.filter((line) => line.startsWith('--#')).length, lines.filter((line) => line.startsWith('X-Evil')).length,
            lines.filter((line) => line.startsWith('Content-Disposition: form-data; name="')).length,
            lines.filter((line) => line.startsWith('Content-Type: ')), lines.length]);
        "#,
    )?;
    assert_eq!(
        logged,
        [json!([
            4,
            0,
            3,
            [
                "Content-Type: application/octet-stream",
                "Content-Type: application/octet-stream"
            ],
            // Two lines of a text part's head, its gap and value; a line more for a file.
            4 + 5 + 5 + 2
        ])]
    );
    Ok(())
}

#[test]
fn fetch_sends_a_blob_and_a_form_with_their_content_type() -> TestResult {
    let host = ok();
    let logged = fetched(
        r"
        const form = new FormData(), file = new File(['abc'], 'n', { type: 'Text/A' });
        form.append('a', 'b');
        const post = (body, headers) => fetch(target, { method: 'POST', body, headers });
        const request = new Request(target, { method: 'POST', body: form });
        // The form as it was when the request was made.
        form.append('late', '');
        (async () => {
            const type = request.headers.get('content-type');
            await post(file);
            await post(new Blob(['abc']).slice(1));
            await post(new Blob([], { type: 'x/y' }), { 'Content-Type': 'own/type' });
            await fetch(request.clone());
            await post(form, { 'content-type': 'own/form' });
            log([type, await request.text()]);
            log(await outcome(fetch(target, { body: file })));
        })();
        ",
        Some(host.clone()),
    )?;
    let seen = host.seen();
    let sent = |index: usize| (seen[index]["headers"].clone(), seen[index]["body"].clone());
    assert_eq!(
        sent(0),
        (json!([["content-type", "text/a"]]), json!(b"abc".to_vec()))
    );
    assert_eq!(sent(1), (json!([]), json!(b"bc".to_vec())));
    assert_eq!(sent(2), (json!([["content-type", "own/type"]]), json!([])));
    let (content_type, text) = (&logged[0][0], logged[0][1].as_str().unwrap());
    let boundary = content_type
        .as_str()
        .and_then(|text| text.strip_prefix("multipart/form-data; boundary="))
        .unwrap();
    // The operating system's random bytes, so only the form of it is known.
    assert_eq!(boundary.len(), BOUNDARY.len());
    assert_ne!(boundary, BOUNDARY);
    assert_eq!(
        text,
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"a\"\r\n\r\nb\r\n--{boundary}--\r\n"
        )
    );
    assert_eq!(
        sent(3),
        (
            json!([["content-type", content_type]]),
            json!(text.as_bytes())
        )
    );
    assert_eq!(sent(4).0, json!([["content-type", "own/form"]]));
    assert_eq!(
        logged[1],
        json!("TypeError: A GET or HEAD request cannot have a body")
    );
    assert_eq!(seen.len(), 5);
    Ok(())
}

#[test]
fn every_form_has_a_boundary_of_its_own_and_none_without_random_bytes() -> TestResult {
    let logged = logged(
        r"
        const types = new Set();
        for (let index = 0; index < 50; index++) types.add(new Response(new FormData()).headers.get('content-type'));
        log(types.size);
        ",
    )?;
    assert_eq!(logged, [json!(50)]);
    let logged = logged_from(
        failing,
        &format!(
            r"{SENT}
            const attempts = [() => new Response(new FormData()),
                () => new Request('https://a/', {{ method: 'POST', body: new FormData() }})];
            log(attempts.map((attempt) => {{
                try {{ attempt(); return 'returned'; }}
                catch (error) {{ return [error instanceof DOMException, error.name]; }}
            }}));
            // A Blob needs no boundary.
            log(new Response(new Blob(['x'], {{ type: 'a/b' }})).headers.get('content-type'));"
        ),
    )?;
    assert_eq!(
        logged,
        [
            json!([[true, "OperationError"], [true, "OperationError"]]),
            json!("a/b")
        ]
    );
    Ok(())
}

#[test]
fn a_body_over_the_limit_is_refused_before_its_bytes_are_joined() -> TestResult {
    let limit = dekto_core::http::MAX_REQUEST_BODY_BYTES;
    let logged = formed(&format!(
        r"
        const limit = {limit}, whole = new Blob([new ArrayBuffer(limit)]);
        // The head and the tail that a form with one empty file `f` has.
        const around = new FormData();
        around.append('f', new Blob());
        const rest = (await new Response(around).bytes()).length;
        const one = (blob) => {{ const form = new FormData(); form.append('f', blob); return form; }};
        const size = async (body) => (await new Response(body).bytes()).length;
        log([await size(whole), await size(one(whole.slice(rest))), code(() => new Response(one(whole.slice(rest - 1))))]);
        const more = new Blob([whole, 'x']), many = new FormData(), words = new FormData();
        log([code(() => new Response(more)), code(() => new Request('https://a/', {{ method: 'POST', body: more }}))]);
        log(await settled(fetch('https://a/', {{ method: 'POST', body: more }})));
        // Joined, this is 16 GB.
        for (let index = 0; index < 1000; index++) many.append('f', whole);
        log(code(() => new Response(many)));
        // Texts that fit only until they are UTF-8 or escaped.
        words.append('w', '€'.repeat(limit / 3 + 1));
        log(code(() => new Response(words)));
        words.set('w', 'x'.repeat(limit));
        log(code(() => new Response(words)));
        "
    ))?;
    let form =
        "TypeError: Network request failed: the form is over the limit of a body [too_large]";
    let blob =
        "TypeError: Network request failed: the request or response is too large [too_large]";
    assert_eq!(
        logged[..4],
        [
            json!([limit, limit, form]),
            json!([blob, blob]),
            json!(blob),
            json!(form),
        ]
    );
    assert!(
        logged[4]
            .as_str()
            .is_some_and(|text| text.starts_with("TypeError: ") && text.ends_with("[too_large]")),
        "{}",
        logged[4]
    );
    assert_eq!(logged[5], json!(form));
    Ok(())
}

#[test]
fn many_entries_and_line_ends_cost_linear_work() -> TestResult {
    let logged = formed(
        r"
        const form = new FormData(), blob = new Blob(['x']);
        for (let index = 0; index < 100000; index++) form.append(`n${index % 10}`, index % 2 === 0 ? 'v' : blob);
        const size = (await new Response(form).bytes()).length;
        form.delete('n0');
        form.set('n1', 'one');
        const ends = new FormData();
        ends.append('\r\n\r'.repeat(100000), '\n'.repeat(1000000));
        ends.append('x', 'no line end'.repeat(100000));
        log([size, [...form].length, (await new Response(ends).bytes()).length]);
        ",
    )?;
    let head = |name: usize| {
        "--\r\nContent-Disposition: form-data; name=\"\"\r\n\r\n\r\n".len() + BOUNDARY.len() + name
    };
    let file = "; filename=\"blob\"\r\nContent-Type: application/octet-stream".len();
    let tail = BOUNDARY.len() + "----\r\n".len();
    let ends = head(200_000 * 6) + 2_000_000 + head(1) + 1_100_000 + tail;
    assert_eq!(
        logged,
        [json!([
            100_000 * (head(2) + 1) + 50_000 * file + tail,
            80_001,
            ends
        ])]
    );
    Ok(())
}

#[test]
fn a_body_is_read_as_a_blob_with_its_content_type() -> TestResult {
    let logged = formed(
        r"
        const read = async (body) => { const blob = await body.blob(); return [blob.type, blob.size, await blob.text()]; };
        log([await read(new Response('abc')), await read(new Response('', { headers: { 'content-type': 'Image/PNG; A=B' } })),
            await read(new Response(new Uint8Array([65]))), await read(new Response(null)),
            await read(new Request('https://a/', { method: 'POST', body: new Blob(['r'], { type: 'x/y' }) }))]);
        const response = new Response('x'), blob = await response.blob();
        log([response.bodyUsed, blob instanceof Blob, blob instanceof File, await settled(response.blob()),
            (await settled(Response.prototype.blob.call({}))).split(':')[0]]);
        // A body that has no single type in its headers keeps the last.
        const two = new Response('x', { headers: [['content-type', 'a/b'], ['Content-Type', 'C/D']] });
        log((await two.blob()).type);
        const streamed = new Response(new Blob(['a', 'b']).stream());
        log(await read(streamed));
        ",
    )?;
    assert_eq!(logged[0][0], json!(["text/plain;charset=utf-8", 3, "abc"]));
    assert_eq!(logged[0][1], json!(["image/png; a=b", 0, ""]));
    assert_eq!(logged[0][2], json!(["", 1, "A"]));
    assert_eq!(logged[0][3], json!(["", 0, ""]));
    assert_eq!(logged[0][4], json!(["x/y", 1, "r"]));
    assert_eq!(
        logged[1],
        json!([
            true,
            true,
            false,
            "TypeError: Body has already been consumed [undefined]",
            "TypeError"
        ])
    );
    assert_eq!(logged[2], json!("c/d"));
    assert_eq!(logged[3], json!(["", 2, "ab"]));
    Ok(())
}

#[test]
fn reading_a_body_as_a_form_is_refused_and_leaves_it_unread() -> TestResult {
    let logged = formed(
        r"
        const form = new FormData();
        form.append('a', 'b');
        const response = new Response(form), request = new Request('https://a/', { method: 'POST', body: form });
        log([await settled(response.formData()), await settled(request.formData()), response.bodyUsed, request.bodyUsed,
            (await response.text()).length === (await request.text()).length]);
        ",
    )?;
    let refused = "TypeError: Reading a body as FormData is not supported [unsupported]";
    assert_eq!(logged, [json!([refused, refused, false, false, true])]);
    Ok(())
}

#[test]
fn a_form_is_encoded_after_a_bundle_patched_everything() -> TestResult {
    let logged = logged_from(
        counting,
        &format!(
            r"{POISON}
            const out = {{ __proto__: null, text: '' }}, typed = Object.getPrototypeOf(Uint8Array.prototype);
            const ResponseType = Response, {{ get }} = Headers.prototype, {{ iterator }} = Symbol;
            const headersOf = getOwnPropertyDescriptor(Response.prototype, 'headers').get;
            poisonAll([String.prototype, String, Date, typed, Object.getPrototypeOf(Uint8Array), Uint8Array, Uint8Array.prototype,
                ArrayBuffer, ArrayBuffer.prototype, TextEncoder.prototype, TextDecoder.prototype, Headers.prototype],
                ['value', 'get', 'set', 'writable', 'enumerable', 'configurable', 'name', 'body', 'type', 'bytes', 'size',
                'filename', 'forms', '0', '1', '2'],
                ['Uint8Array', 'ArrayBuffer', 'TextEncoder', 'TextDecoder', 'String', 'Date', 'Math', 'crypto', 'Blob', 'Headers']);
            // So that `then` below does not ask the poisoned `Promise` for its species.
            poisonConstructor();
            const form = new FormData(), file = new File({{ __proto__: null, [iterator]: () => {{
                let left = 1;
                return {{ __proto__: null, next: () => ({{ __proto__: null, done: left-- === 0, value: 'x' }}) }};
            }} }}, 'q.', {{ __proto__: null, type: 'a/b' }});
            form.append('a\n', 'b\rc');
            form.append('f', file);
            form.append('g', file, 'n');
            form.set('a\n', 'd\n');
            form.delete('g');
            out.members = form.get('f').name + form.has('g') + form.getAll('f').length;
            const entries = form.entries(), first = entries.next();
            out.first = first.value[0] + first.value[1] + first.done;
            const response = new ResponseType(form);
            out.type = apply(get, apply(headersOf, response, []), ['content-type']);
            apply(then, response.text(), [(text) => {{ out.text = text; }}, (error) => {{ out.text = `failed ${{error}}`; }}]);
            later(() => write(stringify(out)));"
        ),
    )?;
    assert_eq!(
        logged,
        [json!({
            "members": "q.false1", "first": "a\nd\nfalse",
            "type": format!("multipart/form-data; boundary={BOUNDARY}"),
            "text": format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"a%0D%0A\"\r\n\r\nd\r\n\r\n\
                 --{BOUNDARY}\r\nContent-Disposition: form-data; name=\"f\"; filename=\"q.\"\r\n\
                 Content-Type: a/b\r\n\r\nx\r\n--{BOUNDARY}--\r\n"
            ),
        })]
    );
    Ok(())
}
