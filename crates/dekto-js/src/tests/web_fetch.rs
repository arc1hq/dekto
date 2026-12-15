//! `fetch`, `Headers`, `Request` and `Response` as `web.js` installs them, run as whole
//! bundles against fake HTTP hosts, on the virtual clock where a test needs timers.

use std::sync::atomic::AtomicUsize;

use super::http::{ACK, Immediate, Keeping, fetching};
use super::*;
use crate::http::tests::response;
use crate::{HttpBusy, HttpHost, HttpReply, HttpTicket};
use dekto_core::http::{
    Header, HeaderList, HeaderName, HeaderValue, HttpError, HttpRequest, HttpResponse, HttpStatus,
    HttpUrl, RedirectMode, ResponseBody,
};
use serde_json::{Value as Json, json};

/// Defines `log(value)`, which logs `JSON.stringify(value)`, `thrown(f)`, which returns
/// `"<name>: <message>"` for what `f` throws or `"returned"`, and `outcome(promise)`, which
/// resolves to the same for a promise, with a rejection's `code` appended when it has one.
const HELPERS: &str = r"
    const log = (value) => console.log(JSON.stringify(value));
    const named = (error) => `${error.name}: ${error.message}` +
        (Object.hasOwn(error, 'code') ? ` [${error.code}]` : '');
    const thrown = (f) => { try { f(); return 'returned'; } catch (error) { return named(error); } };
    const outcome = (promise) => promise.then(() => 'resolved', named);
";

/// What an [`Answering`] host gives each request.
type Answer = dyn Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync;

/// A host that answers every request at once with `answer`'s result for it, and keeps a
/// copy of each request.
pub(super) struct Answering {
    answer: Box<Answer>,
    requests: Mutex<Vec<HttpRequest>>,
    cancels: Arc<AtomicUsize>,
}

impl Answering {
    fn new(
        answer: impl Fn(&HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            answer: Box::new(answer),
            requests: Mutex::default(),
            cancels: Arc::default(),
        })
    }

    /// Each request's method, URL, headers (values as lossy text), body and redirect mode.
    pub(super) fn seen(&self) -> Vec<Json> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| {
                let headers: Vec<Json> = request
                    .headers()
                    .iter()
                    .map(|header| {
                        json!([
                            header.name.as_str(),
                            String::from_utf8_lossy(header.value.as_bytes())
                        ])
                    })
                    .collect();
                json!({
                    "method": request.method().as_str(),
                    "url": request.url().as_str(),
                    "headers": headers,
                    "body": request.body().map(|body| body.as_bytes().to_vec()),
                    "redirect": match request.redirect() {
                        RedirectMode::Follow => "follow",
                        RedirectMode::Error => "error",
                        RedirectMode::Manual => "manual",
                    },
                })
            })
            .collect()
    }
}

impl HttpHost for Answering {
    fn submit(
        &self,
        request: HttpRequest,
        reply: HttpReply,
    ) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        reply.complete((self.answer)(&request), Box::new(()));
        self.requests.lock().unwrap().push(request);
        Ok(Box::new(super::http::Ticket(self.cancels.clone())))
    }
}

/// A host that answers every request 200 with the body `"{}"`.
pub(super) fn ok() -> Arc<Answering> {
    Answering::new(|_| Ok(response(200, b"{}")))
}

/// Runs `body` as a bundle with `fetch` going to `host`, on the virtual clock until it
/// idles, and returns each value it logged. An uncaught exception fails the test.
pub(super) fn fetched(
    body: &str,
    host: Option<Arc<dyn HttpHost>>,
) -> Result<Vec<Json>, Box<dyn StdError>> {
    let (outputs, _) = manual_options(fetching(&format!("{HELPERS}\n{body}"), host), vec![])?;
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

/// A response with `status` and `headers`, from `https://example.test/final`.
fn answer(status: u16, headers: &[(&str, &[u8])], body: &[u8]) -> HttpResponse {
    let mut list = HeaderList::new();
    for (name, value) in headers {
        list.push(Header {
            name: HeaderName::new(name).unwrap(),
            value: HeaderValue::new(value).unwrap(),
        })
        .unwrap();
    }
    HttpResponse {
        status: HttpStatus::new(status).unwrap(),
        headers: list,
        url: HttpUrl::new("https://example.test/final".into()).unwrap(),
        redirected: false,
        body: ResponseBody::new(body.to_vec()).unwrap(),
    }
}

#[test]
fn fetch_and_its_classes_have_the_standard_shape() -> TestResult {
    let logged = fetched(
        r"
        const kinds = (owner) => Object.fromEntries(Reflect.ownKeys(owner)
            .filter((key) => typeof key === 'string' && !['constructor', 'length', 'name',
                'prototype'].includes(key))
            .map((key) => {
                const property = Object.getOwnPropertyDescriptor(owner, key);
                const kind = 'value' in property ? property.value.length : property.set ? 'get/set' : 'get';
                return [key, property.enumerable ? `${kind} enumerable` : kind];
            }));
        const shape = (name) => {
            const property = Object.getOwnPropertyDescriptor(globalThis, name);
            const type = property.value;
            return [name, [property.writable, property.enumerable, property.configurable],
                type.name, type.length,
                type.prototype && Object.getOwnPropertyDescriptor(type.prototype, Symbol.toStringTag)];
        };
        for (const name of ['Headers', 'Request', 'Response', 'fetch']) log(shape(name));
        log(kinds(Headers.prototype));
        log(kinds(Request.prototype));
        log([kinds(Response.prototype), kinds(Response)]);
        const iterator = new Headers().entries();
        log([Headers.prototype[Symbol.iterator] === Headers.prototype.entries,
            Object.prototype.toString.call(iterator),
            Object.getPrototypeOf(Object.getPrototypeOf(iterator)) ===
                Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]())),
            thrown(() => new fetch(target)), thrown(() => Headers()),
            thrown(() => Request.prototype.url), thrown(() => new Request()),
            Reflect.ownKeys(new Request(target)).length, Reflect.ownKeys(new Response()).length]);
        ",
        None,
    )?;
    let tag = |name: &str| json!({"value": name, "writable": false, "enumerable": false, "configurable": true});
    assert_eq!(
        logged[0],
        json!(["Headers", [true, false, true], "Headers", 0, tag("Headers")])
    );
    assert_eq!(
        logged[1],
        json!(["Request", [true, false, true], "Request", 1, tag("Request")])
    );
    assert_eq!(
        logged[2],
        json!([
            "Response",
            [true, false, true],
            "Response",
            0,
            tag("Response")
        ])
    );
    assert_eq!(
        logged[3],
        json!(["fetch", [true, false, true], "fetch", 1, null])
    );
    assert_eq!(
        logged[4],
        json!({"append": 2, "delete": 1, "get": 1, "getSetCookie": 0, "has": 1, "set": 2,
            "forEach": 1, "entries": 0, "keys": 0, "values": 0})
    );
    let body = json!({"body": "get", "bodyUsed": "get", "arrayBuffer": 0, "blob": 0, "bytes": 0,
        "formData": 0, "json": 0, "text": 0, "clone": 0});
    let mut request = json!({"method": "get", "url": "get", "headers": "get",
        "destination": "get", "referrer": "get", "referrerPolicy": "get", "mode": "get",
        "credentials": "get", "cache": "get", "redirect": "get", "integrity": "get",
        "keepalive": "get", "isReloadNavigation": "get", "isHistoryNavigation": "get",
        "signal": "get", "duplex": "get"});
    request
        .as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    assert_eq!(logged[5], request);
    let mut response = json!({"type": "get", "url": "get", "redirected": "get", "status": "get",
        "ok": "get", "statusText": "get", "headers": "get"});
    response
        .as_object_mut()
        .unwrap()
        .extend(body.as_object().unwrap().clone());
    assert_eq!(logged[6], json!([response, {"error": 0, "json": 1}]));
    assert_eq!(
        logged[7],
        json!([
            true,
            "[object Headers Iterator]",
            true,
            "TypeError: not a constructor",
            "TypeError: class constructors must be invoked with 'new'",
            "TypeError: private class field '#url' does not exist",
            "TypeError: Request requires 1 argument, but only 0 present",
            0,
            0
        ])
    );
    Ok(())
}

#[test]
fn headers_normalise_combine_sort_and_iterate_live() -> TestResult {
    let logged = fetched(
        r"
        const headers = new Headers([['B', ' two\t'], ['a', '1'], ['Set-Cookie', 'x=1'],
            ['set-cookie', 'y=2'], ['b', 'three'], ['latin', 'é']]);
        log([[...headers], headers.get('B'), headers.get('missing'), headers.getSetCookie(),
            headers.has('LATIN'), headers.get('latin').charCodeAt(0)]);
        const live = headers.keys();
        const first = live.next().value;
        headers.set('a', 'replaced');
        headers.append('0', 'zero');
        headers.delete('b');
        log([first, live.next().value, [...headers.keys()], headers.get('a')]);
        const seen = [];
        headers.forEach(function (value, name, owner) { seen.push([name, value, owner === headers, this]); }, 'that');
        log(seen);
        log([[...new Headers({Accept: 'json', 'X-Empty': ''})], [...new Headers(headers)].length,
            [...new Headers(new Map([['m', 'v']]))]]);
        ",
        None,
    )?;
    assert_eq!(
        logged[0],
        json!([
            [
                ["a", "1"],
                ["b", "two, three"],
                ["latin", "é"],
                ["set-cookie", "x=1"],
                ["set-cookie", "y=2"]
            ],
            "two, three",
            null,
            ["x=1", "y=2"],
            true,
            233
        ])
    );
    assert_eq!(
        logged[1],
        json!([
            "a",
            "a",
            ["0", "a", "latin", "set-cookie", "set-cookie"],
            "replaced"
        ])
    );
    assert_eq!(
        logged[2],
        json!([
            ["0", "zero", true, "that"],
            ["a", "replaced", true, "that"],
            ["latin", "é", true, "that"],
            ["set-cookie", "x=1", true, "that"],
            ["set-cookie", "y=2", true, "that"]
        ])
    );
    assert_eq!(
        logged[3],
        json!([[["accept", "json"], ["x-empty", ""]], 5, [["m", "v"]]])
    );
    Ok(())
}

#[test]
fn headers_refuse_names_and_values_that_are_not_tokens_or_byte_strings() -> TestResult {
    let logged = fetched(
        r"
        const headers = new Headers();
        log(['a b', 'é', '', 'Ā', 'x:y'].map((name) => thrown(() => new Headers([[name, 'v']]))));
        log(['nul\u0000', 'line\nbreak', 'c\rr', 'Ā', '\ud800'].map((value) =>
            thrown(() => headers.set('n', value))));
        log([thrown(() => new Headers([['a', 'b', 'c']])), thrown(() => new Headers([['a']])),
            thrown(() => new Headers(['ab'])), thrown(() => new Headers(7)),
            thrown(() => new Headers(null)), thrown(() => new Headers({[Symbol('s')]: 'v'}))]);
        log([thrown(() => headers.append('a')), thrown(() => Headers.prototype.get.call({}, 'a'))]);
        fetch(target, {headers: {'X-Bell': 'ring\u0007'}}).catch((error) => log(named(error)));
        fetch(target, {headers: {'X-Wide': 'Ā'}}).catch((error) => log(named(error)));
        ",
        Some(ok()),
    )?;
    assert_eq!(
        logged[0],
        json!([
            "TypeError: Invalid header name: \"a b\"",
            "TypeError: Invalid header name: \"é\"",
            "TypeError: Invalid header name: \"\"",
            "TypeError: Cannot convert to a ByteString: the character at 0 is above U+00FF",
            "TypeError: Invalid header name: \"x:y\""
        ])
    );
    assert_eq!(
        logged[1],
        json!([
            "TypeError: Invalid header value",
            "TypeError: Invalid header value",
            "TypeError: Invalid header value",
            "TypeError: Cannot convert to a ByteString: the character at 0 is above U+00FF",
            "TypeError: Cannot convert to a ByteString: the character at 0 is above U+00FF"
        ])
    );
    assert_eq!(
        logged[2],
        json!([
            "TypeError: Each header must have a name and a value",
            "TypeError: Each header must have a name and a value",
            "TypeError: Each header must be an iterable",
            "TypeError: The headers must be an object",
            "TypeError: The headers must be an object",
            "TypeError: cannot convert symbol to string"
        ])
    );
    assert_eq!(
        logged[3],
        json!([
            "TypeError: append requires 2 arguments, but only 1 present",
            "TypeError: private class field '#list' does not exist"
        ])
    );
    // Native refuses a control byte the standard allows; the prelude refuses a wide one.
    assert_eq!(
        logged[4..],
        [
            json!("TypeError: Network request failed: the request is invalid [invalid_argument]"),
            json!("TypeError: Cannot convert to a ByteString: the character at 0 is above U+00FF")
        ]
    );
    Ok(())
}

#[test]
fn every_body_type_is_sent_as_its_bytes_with_its_default_content_type() -> TestResult {
    let host = ok();
    let logged = fetched(
        r"
        const post = (body, headers) => fetch(target, {method: 'POST', body, headers});
        const buffer = new Uint8Array([1, 2, 3, 4, 5]).buffer;
        const detached = new ArrayBuffer(4);
        detached.transfer();
        const snapshot = new Uint8Array([7, 7]);
        const request = new Request(target, {method: 'PUT', body: snapshot});
        snapshot[0] = 0;
        const sent = [post('hé\ud800'), post(new String('obj')),
            post(new URLSearchParams([['a b', 'é'], ['c', '&']])), post(buffer),
            post(new Uint8Array(buffer, 1, 2)), post(new Int16Array([258])),
            post(new DataView(buffer, 3)), post(detached), post(5), post(false),
            post('typed', {'Content-Type': 'application/custom'}), fetch(request),
            fetch(target, {method: 'POST', body: null}), fetch(target, {method: 'POST'})];
        Promise.all(sent).then(() => log('sent'));
        ",
        Some(host.clone()),
    )?;
    assert_eq!(logged, [json!("sent")]);
    let text = json!([["content-type", "text/plain;charset=UTF-8"]]);
    let none = json!([]);
    let expected = [
        (json!([104, 195, 169, 239, 191, 189]), text.clone()),
        (json!([111, 98, 106]), text.clone()),
        (
            json!(b"a+b=%C3%A9&c=%26".to_vec()),
            json!([[
                "content-type",
                "application/x-www-form-urlencoded;charset=UTF-8"
            ]]),
        ),
        (json!([1, 2, 3, 4, 5]), none.clone()),
        (json!([2, 3]), none.clone()),
        (json!([2, 1]), none.clone()),
        (json!([4, 5]), none.clone()),
        (json!([]), none.clone()),
        (json!([53]), text.clone()),
        (json!(b"false".to_vec()), text),
        (
            json!(b"typed".to_vec()),
            json!([["content-type", "application/custom"]]),
        ),
        (json!([7, 7]), none.clone()),
    ];
    let seen = host.seen();
    assert_eq!(seen.len(), expected.len() + 2);
    for (index, (body, headers)) in expected.into_iter().enumerate() {
        assert_eq!(seen[index]["body"], body, "body {index}");
        assert_eq!(seen[index]["headers"], headers, "headers {index}");
    }
    assert_eq!(seen[11]["method"], "PUT");
    for request in &seen[12..] {
        assert_eq!(request["body"], Json::Null);
        assert_eq!(request["headers"], none);
    }
    Ok(())
}

#[test]
fn bodies_of_other_kinds_and_bodies_on_get_or_head_are_refused() -> TestResult {
    let logged = fetched(
        r"
        const refused = [{}, [1], () => {}, new SharedArrayBuffer(2),
            new Uint8Array(new SharedArrayBuffer(2)), {getReader() {}}, Symbol('s')];
        Promise.all(refused.map((body) => outcome(fetch(target, {method: 'POST', body}))))
            .then(log);
        Promise.all([outcome(fetch(target, {body: 'x'})),
            outcome(fetch(target, {method: 'head', body: new ArrayBuffer(0)})),
            outcome(fetch(target, {method: 'GET', body: null}))]).then(log);
        log([thrown(() => new Request(target, {body: 'x'})), thrown(() => new Response({}))]);
        ",
        Some(ok()),
    )?;
    let unsupported = "TypeError: The body must be a string, an ArrayBuffer, an ArrayBufferView, a Blob, a FormData or URLSearchParams";
    let shared = "TypeError: A SharedArrayBuffer cannot be a body";
    let get = "TypeError: A GET or HEAD request cannot have a body";
    assert_eq!(logged[0], json!([get, json!(unsupported)]));
    assert_eq!(
        logged[1],
        json!([
            unsupported,
            unsupported,
            "TypeError: The body must not be a function",
            shared,
            shared,
            unsupported,
            "TypeError: cannot convert symbol to string"
        ])
    );
    assert_eq!(logged[2], json!([get, get, "resolved"]));
    Ok(())
}

#[test]
fn a_body_is_read_once_and_json_rejects_what_does_not_parse() -> TestResult {
    let logged = fetched(
        r"
        (async () => {
            const response = await fetch(target);
            const first = await response.text();
            log([first, response.bodyUsed, await outcome(response.text()),
                await outcome(response.json()), thrown(() => response.clone())]);
            const bad = new Response('{nope');
            log([await outcome(bad.json()), bad.bodyUsed, await outcome(bad.json())]);
            const bytes = new Response(new Uint8Array([0xef, 0xbb, 0xbf, 0x68, 0xff]));
            const decoded = await bytes.clone().text();
            const view = await bytes.clone().bytes();
            const buffer = await bytes.arrayBuffer();
            log([decoded, view instanceof Uint8Array, [...view],
                buffer instanceof ArrayBuffer, buffer.byteLength]);
            const empty = new Response(null);
            log([await empty.text(), await empty.text(), empty.bodyUsed, empty.body,
                (await empty.arrayBuffer()).byteLength]);
            const unsupported = new Response('x');
            log([await outcome(unsupported.formData()), unsupported.bodyUsed, await unsupported.text()]);
            log([await outcome(Response.prototype.text.call({})),
                await outcome(Request.prototype.json.call(new Response('1')))]);
        })();
        ",
        Some(ok()),
    )?;
    let used = "TypeError: Body has already been consumed";
    assert_eq!(logged[0], json!(["{}", true, used, used, used]));
    assert_eq!(
        logged[1],
        json!([
            "SyntaxError: Expected property name or '}' in JSON at position 1 (line 1 column 2)",
            true,
            used
        ])
    );
    assert_eq!(
        logged[2],
        json!(["h\u{fffd}", true, [0xef, 0xbb, 0xbf, 0x68, 0xff], true, 5])
    );
    assert_eq!(logged[3], json!(["", "", false, null, 0]));
    assert_eq!(
        logged[4],
        json!([
            "TypeError: Reading a body as FormData is not supported [unsupported]",
            false,
            "x"
        ])
    );
    assert_eq!(
        logged[5],
        json!([
            "TypeError: private class field '#body' does not exist",
            "TypeError: private class field '#body' does not exist"
        ])
    );
    Ok(())
}

#[test]
fn responses_construct_clone_and_guard_their_headers_as_the_standard_says() -> TestResult {
    let host = Answering::new(|_| Ok(answer(201, &[("x-one", b"1")], b"net")));
    let logged = fetched(
        r"
        (async () => {
            const made = new Response('body', {status: 299, statusText: 'Fine é',
                headers: {'x-a': 'a'}});
            log([made.status, made.ok, made.statusText, made.type, made.url, made.redirected,
                [...made.headers]]);
            made.headers.append('x-b', 'b');
            const copy = made.clone();
            log([await made.text(), await copy.text(), copy.status, [...copy.headers]]);
            log([200, 599, 65536 + 204, 'NaN', 600].map((status) =>
                thrown(() => new Response(null, {status}))));
            log([thrown(() => new Response('x', {status: 204})),
                thrown(() => new Response(null, {status: 204})),
                thrown(() => new Response(null, {statusText: 'bad\n'})),
                new Response(null, {status: 304}).status]);
            const json = Response.json({a: [1]}, {status: 202, headers: {'content-type': 'x/y'}});
            log([json.status, json.headers.get('content-type'), await json.json(),
                Response.json('s').headers.get('content-type'), thrown(() => Response.json(undefined))]);
            const error = Response.error();
            log([error.type, error.status, error.ok, thrown(() => error.headers.set('a', 'b'))]);
            const network = await fetch(target);
            const twin = network.clone();
            log([twin.type, twin.status, twin.url, [...twin.headers], await twin.text(),
                await network.text(), thrown(() => network.headers.set('a', 'b')),
                thrown(() => twin.headers.delete('x-one')), [...network.headers]]);
            const original = new Response(new Uint8Array([1]));
            const cloned = original.clone();
            log((await original.arrayBuffer()) !== (await cloned.arrayBuffer()));
        })();
        ",
        Some(host),
    )?;
    assert_eq!(
        logged,
        [
            json!([
                299,
                true,
                "Fine é",
                "default",
                "",
                false,
                [["content-type", "text/plain;charset=UTF-8"], ["x-a", "a"]]
            ]),
            json!([
                "body",
                "body",
                299,
                [
                    ["content-type", "text/plain;charset=UTF-8"],
                    ["x-a", "a"],
                    ["x-b", "b"]
                ]
            ]),
            json!([
                "returned",
                "returned",
                "returned",
                "RangeError: The status must be in the range 200 to 599",
                "RangeError: The status must be in the range 200 to 599"
            ]),
            json!([
                "TypeError: A response with status 204 cannot have a body",
                "returned",
                "TypeError: Invalid statusText",
                304
            ]),
            json!([202, "x/y", {"a": [1]}, "application/json",
                "TypeError: The data cannot be serialised as JSON"]),
            json!(["error", 0, false, "TypeError: Headers are immutable"]),
            json!([
                "basic",
                201,
                "https://example.test/final",
                [["x-one", "1"]],
                "net",
                "net",
                "TypeError: Headers are immutable",
                "TypeError: Headers are immutable",
                [["x-one", "1"]]
            ]),
            json!(true),
        ]
    );
    Ok(())
}

#[test]
fn a_request_made_from_a_request_takes_its_body_and_follows_its_signal() -> TestResult {
    let host = ok();
    let logged = fetched(
        r"
        (async () => {
            const controller = new AbortController();
            const source = new Request('https://example.test/a', {method: 'patch',
                headers: {'x-a': '1'}, body: 'payload', redirect: 'error',
                signal: controller.signal, credentials: 'include', mode: 'no-cors'});
            log([source.method, source.url, source.redirect, source.credentials, source.mode,
                source.cache, source.referrer, source.destination, source.keepalive,
                source.duplex, source.body, source.bodyUsed]);
            const clone = source.clone();
            const derived = new Request(source, {headers: {'x-b': '2'}});
            log([source.bodyUsed, derived.bodyUsed, derived.method, derived.url,
                derived.redirect, [...derived.headers], [...clone.headers],
                derived.signal === source.signal, derived.signal.aborted]);
            log([thrown(() => new Request(source)), thrown(() => source.clone()),
                new Request(source, {body: 'new'}).bodyUsed, await clone.text(),
                await derived.text()]);
            controller.abort('why');
            log([source.signal.aborted, derived.signal.reason, clone.signal.reason]);
            const sent = new Request(target, {method: 'POST', body: 'once'});
            await fetch(sent);
            log([sent.bodyUsed, await outcome(fetch(sent)),
                await outcome(fetch(new Request(target), {method: 'GET'}))]);
            const methods = ['get', 'Delete', 'options', 'patch', 'MyVerb', 'head', 'put', 'post'];
            log(methods.map((method) => new Request(target, {method}).method));
            log(['CONNECT', 'trace', 'Track', 'GE T', ''].map((method) =>
                thrown(() => new Request(target, {method}))));
            log([thrown(() => new Request(target, {redirect: 'Follow'})),
                thrown(() => new Request(target, {signal: {aborted: false}})),
                new Request(target, {signal: null}).signal.aborted,
                new Request(new URL('https://example.test/u#frag')).url,
                thrown(() => new Request('/relative'))]);
        })();
        ",
        Some(host.clone()),
    )?;
    assert_eq!(
        logged,
        [
            json!([
                "patch",
                "https://example.test/a",
                "error",
                "same-origin",
                "cors",
                "default",
                "about:client",
                "",
                false,
                "half",
                null,
                false
            ]),
            json!([
                true,
                false,
                "patch",
                "https://example.test/a",
                "error",
                [["x-b", "2"]],
                [["content-type", "text/plain;charset=UTF-8"], ["x-a", "1"]],
                false,
                false
            ]),
            json!([
                "TypeError: Body has already been consumed",
                "TypeError: Body has already been consumed",
                false,
                "payload",
                "payload"
            ]),
            json!([true, "why", "why"]),
            json!([
                true,
                "TypeError: Body has already been consumed",
                "resolved"
            ]),
            json!([
                "GET", "DELETE", "OPTIONS", "patch", "MyVerb", "HEAD", "PUT", "POST"
            ]),
            json!([
                "TypeError: The method \"CONNECT\" is not allowed",
                "TypeError: The method \"trace\" is not allowed",
                "TypeError: The method \"Track\" is not allowed",
                "TypeError: Invalid method: \"GE T\"",
                "TypeError: Invalid method: \"\""
            ]),
            json!([
                "TypeError: Invalid redirect mode: \"Follow\"",
                "TypeError: signal must be an AbortSignal",
                false,
                "https://example.test/u#frag",
                "TypeError: Invalid URL"
            ]),
        ]
    );
    assert_eq!(host.seen()[0]["body"], json!(b"once".to_vec()));
    Ok(())
}

#[test]
fn fetch_rejects_its_argument_errors_and_never_throws() -> TestResult {
    let host = ok();
    let logged = fetched(
        r"
        const calls = [() => fetch(), () => fetch('/relative'), () => fetch('nope:'),
            () => fetch('https://user:pw@example.test/'), () => fetch(target, 7),
            () => fetch(target, {headers: 7}), () => fetch(target, {method: 'CONNECT'}),
            () => fetch('https://example.test/' + 'a'.repeat(40000)),
            () => fetch(target, {method: 'POST', body: 'x'.repeat(2 ** 24 + 1)}),
            () => fetch({toString() { throw new RangeError('mine'); }})];
        const results = calls.map((call) => {
            try { return outcome(call()); } catch (error) { return `threw ${named(error)}`; }
        });
        Promise.all(results).then(log);
        ",
        Some(host.clone()),
    )?;
    let too_large = "TypeError: Network request failed: input is over the limit of";
    assert_eq!(
        logged,
        [json!([
            "TypeError: fetch requires 1 argument, but only 0 present",
            "TypeError: Invalid URL",
            "resolved",
            "TypeError: A request URL must not include credentials",
            "TypeError: init must be an object",
            "TypeError: The headers must be an object",
            "TypeError: The method \"CONNECT\" is not allowed",
            format!("{too_large} 32768 bytes [too_large]"),
            format!("{too_large} 16777216 bytes [too_large]"),
            "RangeError: mine",
        ])]
    );
    // `nope:` parses, and native policy is dekto-net's: the fake host took it.
    assert_eq!(host.seen().len(), 1);
    Ok(())
}

#[test]
fn an_aborted_signal_rejects_with_its_reason_and_sends_nothing() -> TestResult {
    let host = ok();
    let logged = fetched(
        r"
        const reason = {custom: true};
        Promise.all([outcome(fetch(target, {signal: AbortSignal.abort()})),
            fetch(target, {signal: AbortSignal.abort(reason)}).catch((error) => error === reason),
            outcome(fetch(new Request(target, {signal: AbortSignal.abort()})))]).then(log);
        ",
        Some(host.clone()),
    )?;
    assert_eq!(
        logged,
        [json!([
            "AbortError: signal is aborted without reason",
            true,
            "AbortError: signal is aborted without reason"
        ])]
    );
    assert!(host.seen().is_empty());
    Ok(())
}

#[test]
fn aborting_in_flight_rejects_at_once_with_the_reason_and_cancels_the_request() -> TestResult {
    let host = Arc::new(Keeping::default());
    let logged = fetched(
        r"
        const controller = new AbortController();
        const order = [];
        const reason = new Error('stop');
        fetch(target, {signal: controller.signal}).then(() => order.push('resolved'),
            (error) => order.push(error === reason));
        const any = new AbortController();
        fetch(target, {signal: AbortSignal.any([any.signal])})
            .catch((error) => order.push(error.name));
        controller.abort(reason);
        order.push('aborted');
        any.abort();
        Promise.resolve().then(() => {
            log(order);
            // A request sent after the aborts sees their cancels at the host.
            fetch(target);
        });
        ",
        Some(host.clone()),
    )?;
    assert_eq!(logged, [json!(["aborted", true, "AbortError"])]);
    let submitted = host.take();
    let cancelled: Vec<usize> = submitted.iter().map(|kept| kept.cancelled_before).collect();
    assert_eq!(cancelled, [0, 0, 2]);
    Ok(())
}

#[test]
fn aborting_after_the_response_arrived_changes_nothing() -> TestResult {
    let host = ok();
    let logged = fetched(
        r"
        (async () => {
            const controller = new AbortController();
            const response = await fetch(target, {signal: controller.signal});
            // Arrivals keep their order, so the first body is there once the second is.
            await (await fetch(target)).text();
            controller.abort();
            log([response.status, await response.text(), controller.signal.aborted]);
        })();
        ",
        Some(host.clone()),
    )?;
    assert_eq!(logged, [json!([200, "{}", true])]);
    assert_eq!(host.cancels.load(Ordering::SeqCst), 0);
    Ok(())
}

#[test]
fn a_timeout_signal_aborts_the_request_on_the_virtual_clock() -> TestResult {
    let host = Arc::new(Keeping::default());
    let logged = fetched(
        r"
        const started = performance.now();
        fetch(target, {signal: AbortSignal.timeout(50)}).catch((error) => {
            log([error.name, error.message, performance.now() - started]);
            fetch(target);
        });
        setTimeout(() => log('49'), 49);
        ",
        Some(host.clone()),
    )?;
    assert_eq!(
        logged,
        [json!("49"), json!(["TimeoutError", "signal timed out", 50])]
    );
    let cancelled: Vec<usize> = host
        .take()
        .iter()
        .map(|kept| kept.cancelled_before)
        .collect();
    assert_eq!(cancelled, [0, 1]);
    Ok(())
}

#[test]
fn a_manual_redirect_resolves_with_the_redirect_response_itself() -> TestResult {
    let host = Answering::new(|request| {
        Ok(match request.redirect() {
            RedirectMode::Manual => answer(302, &[("location", b"/next")], b""),
            _ => answer(200, &[], b"followed"),
        })
    });
    let logged = fetched(
        r"
        (async () => {
            const response = await fetch(target, {redirect: 'manual'});
            log([response.status, response.ok, response.type, response.redirected, response.url,
                response.headers.get('location'), await response.text()]);
            const followed = await fetch(target);
            log([followed.status, await followed.text()]);
        })();
        ",
        Some(host.clone()),
    )?;
    assert_eq!(
        logged,
        [
            json!([
                302,
                false,
                "basic",
                false,
                "https://example.test/final",
                "/next",
                ""
            ]),
            json!([200, "followed"]),
        ]
    );
    let modes: Vec<Json> = host
        .seen()
        .iter()
        .map(|request| request["redirect"].clone())
        .collect();
    assert_eq!(modes, [json!("manual"), json!("follow")]);
    Ok(())
}

/// Every way a request fails, in the order [`failed`] gives them.
const ERRORS: [HttpError; 16] = [
    HttpError::Timeout,
    HttpError::Connect,
    HttpError::Broken,
    HttpError::Tls,
    HttpError::Certificate,
    HttpError::Protocol,
    HttpError::Redirect,
    HttpError::TooLarge,
    HttpError::Denied,
    HttpError::Busy,
    HttpError::Stopped,
    HttpError::Reentrant,
    HttpError::TokenExhausted,
    HttpError::Unavailable,
    HttpError::InvalidArgument,
    HttpError::Crashed,
];

/// Logs one array: for each of [`ERRORS`], the value of the JS expression `shown` for the
/// `error` a `fetch` that failed with it rejects with.
fn failed(shown: &str) -> Result<Vec<Json>, Box<dyn StdError>> {
    let next = AtomicUsize::new(0);
    let host = Answering::new(move |_| Err(ERRORS[next.fetch_add(1, Ordering::SeqCst)]));
    fetched(
        &format!(
            r"
            const failures = [];
            for (let i = 0; i < {}; i++)
                failures.push(fetch(target).catch((error) => {shown}));
            Promise.all(failures).then(log);
            ",
            ERRORS.len()
        ),
        Some(host),
    )
}

#[test]
fn network_failures_reject_with_type_errors_that_carry_their_codes() -> TestResult {
    let logged = failed("[error instanceof TypeError, Object.keys(error).join(), named(error)]")?;
    let expected: Vec<Json> = ERRORS
        .iter()
        .map(|error| {
            json!([
                true,
                "code",
                format!(
                    "TypeError: Network request failed: {error} [{}]",
                    error.code()
                )
            ])
        })
        .collect();
    assert_eq!(logged, [Json::Array(expected)]);
    let without = fetched("outcome(fetch(target)).then(log);", None)?;
    assert_eq!(
        without,
        [json!(
            "TypeError: Network request failed: networking is unavailable [unavailable]"
        )]
    );
    Ok(())
}

/// Libraries made for Node look for these names to decide whether to send a request again.
#[test]
fn only_a_failure_a_retry_can_mend_has_a_cause_with_the_code_node_gives_it() -> TestResult {
    let logged = failed(
        r"(() => {
            const own = Object.getOwnPropertyDescriptor(error, 'cause');
            // As the packages look for a timeout: in both texts at once.
            const timeout = /timed? ?out/i.test(String(error) + String(error.cause));
            if (own === undefined) return ['cause' in error, timeout];
            const { value: cause, ...attributes } = own;
            return [attributes, timeout, Object.getPrototypeOf(cause) === Error.prototype,
                Object.keys(cause), named(cause), 'cause' in cause];
        })()",
    )?;
    let expected: Vec<Json> = ERRORS
        .iter()
        .map(|error| {
            let code = match error {
                HttpError::Connect => "ECONNREFUSED",
                HttpError::Broken | HttpError::Protocol => "ECONNRESET",
                HttpError::Timeout => "ETIMEDOUT",
                _ => return json!([false, false]),
            };
            json!([
                {"writable": true, "enumerable": false, "configurable": true},
                matches!(error, HttpError::Timeout),
                true,
                ["code"],
                format!("Error: {error} [{code}]"),
                false,
            ])
        })
        .collect();
    assert_eq!(logged, [Json::Array(expected)]);
    // Neither a refused argument nor an abort is a failure of the network.
    let others = fetched(
        r"
        const aborted = new AbortController();
        aborted.abort();
        Promise.all([fetch(target, {signal: aborted.signal}), fetch('nope'),
            fetch(target, {headers: {'a b': 'c'}}), fetch(target, {headers: {a: '\u0007'}})]
            .map((request) => request.catch((error) => [error.name, 'cause' in error])))
            .then(log);
        ",
        Some(ok()),
    )?;
    assert_eq!(
        others,
        [json!([
            ["AbortError", false],
            ["TypeError", false],
            ["TypeError", false],
            ["TypeError", false],
        ])]
    );
    Ok(())
}

#[test]
fn a_large_body_reaches_the_host_intact() -> TestResult {
    let host = ok();
    let size = 9 * 1024 * 1024 + 7;
    let logged = fetched(
        &format!(
            r"
            const body = new Uint8Array({size});
            for (let i = 0; i < 251; i++) body[i] = i;
            for (let filled = 251; filled < body.length; filled *= 2) body.copyWithin(filled, 0, filled);
            fetch(target, {{method: 'POST', body: body.buffer}}).then((response) =>
                log(response.status));
            "
        ),
        Some(host.clone()),
    )?;
    assert_eq!(logged, [json!(200)]);
    let requests = host.requests.lock().unwrap();
    let bytes = requests[0].body().unwrap().as_bytes();
    assert_eq!(bytes.len(), size);
    let wrong = bytes
        .iter()
        .enumerate()
        .position(|(index, &byte)| usize::from(byte) != index % 251);
    assert_eq!(wrong, None);
    Ok(())
}

#[test]
fn a_bundle_cannot_reach_the_request_primitive_through_any_object_or_stack() -> TestResult {
    let host = Answering::new(|_| Ok(answer(200, &[("a", b"1")], b"x")));
    let logged = fetched(
        r"
        (async () => {
            const sites = [];
            Error.prepareStackTrace = (error, list) => {
                for (const site of list)
                    sites.push([site.isNative(), site.getFileName(), site.getFunctionName()]);
                return '';
            };
            // Refused by native while `send` runs, then by the prelude around it.
            await outcome(fetch(target, {headers: {a: '\u0007'}}));
            await outcome(fetch(target, {headers: {'a b': 'c'}}));
            await outcome(fetch(target, {method: 'X'.repeat(65)}));
            Error.prepareStackTrace = undefined;
            log([[...new Set(sites.filter((site) => site[0]).map((site) => site[2]))].sort(),
                [...new Set(sites.map((site) => site[1]))].sort(),
                sites.some((site) => ['send', 'cancel'].includes(site[2]))]);
            const seen = new Set(), found = [];
            const visit = (value, path, depth) => {
                if (value === null || (typeof value !== 'object' && typeof value !== 'function')) return;
                if (seen.has(value) || depth > 6) return;
                seen.add(value);
                for (const key of Reflect.ownKeys(value)) {
                    const name = String(key);
                    if (['send', 'cancel', 'requestOf', 'networkResponse', 'web'].includes(name))
                        found.push(`${path}.${name}`);
                    const property = Object.getOwnPropertyDescriptor(value, key);
                    if ('value' in property) visit(property.value, `${path}.${name}`, depth + 1);
                    visit(property.get, `${path}.${name}[get]`, depth + 1);
                    visit(property.set, `${path}.${name}[set]`, depth + 1);
                }
                visit(Object.getPrototypeOf(value), `${path}.__proto__`, depth + 1);
            };
            const request = new Request(target, {method: 'POST', body: 'x'});
            const response = await fetch(target);
            visit(globalThis, 'globalThis', 0);
            visit({request, response, headers: response.headers,
                iterator: response.headers.entries(), clone: request.clone(),
                pending: fetch(target), error: await fetch('nope').catch((error) => error)},
                'samples', 0);
            log(found);
        })();
        ",
        Some(host),
    )?;
    assert_eq!(
        logged,
        [
            json!([["Promise"], ["dekto:web", null, "test-bundle.js"], false]),
            json!([])
        ]
    );
    Ok(())
}

#[test]
fn patched_prototypes_and_globals_do_not_change_fetch() -> TestResult {
    let host = Answering::new(|request| {
        if request.url().as_str().ends_with("/gone") {
            return Err(HttpError::Connect);
        }
        Ok(answer(
            201,
            &[("b", b"2"), ("a", b"1"), ("set-cookie", b"c")],
            b"{\"ok\":true}",
        ))
    });
    let logged = fetched(
        r"
        (async () => {
            const {defineProperty} = Object, stringify = JSON.stringify,
                get = Headers.prototype.get, Params = URLSearchParams;
            const poison = () => { throw new Error('poisoned'); };
            // Members of the native response, the internal records and arrays, and the
            // init members given; an absent init member is read through the prototype.
            const members = ['status', 'url', 'headers', 'body', 'redirected', 'code', 'cause',
                'message', 'bytes', 'used', 'method', '0', '1', '-1'];
            const groups = [
                [Array.prototype, ['push', 'map', 'join', 'sort', 'slice', Symbol.iterator]],
                [String.prototype, ['toLowerCase', 'toUpperCase', 'charCodeAt', 'slice',
                    'toWellFormed', 'valueOf', 'concat']],
                [Promise.prototype, ['then', 'catch']], [JSON, ['parse', 'stringify']],
                [Object, ['getOwnPropertyDescriptor', 'defineProperty']],
                [Reflect, ['apply', 'ownKeys']],
                [Object.getPrototypeOf(Uint8Array.prototype), ['set', 'subarray']],
                [Headers.prototype, ['append', 'has', 'get', 'set']],
                [AbortSignal, ['any']], [Error, ['captureStackTrace']],
                [Error.prototype, ['code', 'cause', 'message', 'name', 'toString']]];
            const globals = ['Promise', 'Uint8Array', 'TypeError', 'Error', 'URL', 'Request',
                'AbortSignal', 'Headers', 'JSON'];
            // Index loops: the array iterator is poisoned too.
            for (let group = 0; group < groups.length; group++)
                for (let name = 0; name < groups[group][1].length; name++)
                    defineProperty(groups[group][0], groups[group][1][name], {value: poison});
            for (let name = 0; name < members.length; name++)
                defineProperty(Object.prototype, members[name], {get: poison, set: poison,
                    configurable: true});
            // What a property descriptor may have. These two stay to the end.
            const accessors = ['get', 'set'];
            for (let name = 0; name < accessors.length; name++)
                defineProperty(Object.prototype, accessors[name],
                    {__proto__: null, get: poison, set: poison});
            for (let name = 0; name < globals.length; name++) globalThis[globals[name]] = undefined;
            const response = await fetch(target, {method: 'POST', body: new Params('q=1'),
                headers: {'x-z': ' z '}});
            const status = response.status, a = get.call(response.headers, 'A');
            let gone = 'resolved';
            try { await fetch('https://example.test/gone'); } catch (error) { gone = error; }
            for (let name = 0; name < members.length; name++) delete Object.prototype[members[name]];
            gone = [gone.code, gone.message, gone.cause.code, gone.cause.message];
            const text = await response.text();
            // `then`, `catch` and `concat` are still poisoned.
            let failed = 'resolved';
            try { await fetch('https://example.test/', {headers: {a: '\u0007'}}); }
            catch (error) { failed = [error.constructor.name, error.code, error.message]; }
            console.log(stringify([status, a, text, failed, gone]));
        })();
        ",
        Some(host.clone()),
    )?;
    assert_eq!(
        logged,
        [json!([
            201,
            "1",
            "{\"ok\":true}",
            [
                "TypeError",
                "invalid_argument",
                "Network request failed: the request is invalid"
            ],
            [
                "connect",
                "Network request failed: could not connect to the server",
                "ECONNREFUSED",
                "could not connect to the server"
            ]
        ])]
    );
    let seen = host.seen();
    assert_eq!(seen[0]["body"], json!(b"q=1".to_vec()));
    assert_eq!(
        seen[0]["headers"],
        json!([
            ["x-z", "z"],
            [
                "content-type",
                "application/x-www-form-urlencoded;charset=UTF-8"
            ]
        ])
    );
    Ok(())
}

#[test]
fn a_signal_shared_by_many_fetches_keeps_nothing_of_them_once_they_settle() {
    let host = Arc::new(Immediate::default());
    let mut running = Running::start(fetching(
        &format!(
            r"
            {ACK}
            const controller = new AbortController();
            const burst = async (count) => {{
                for (let i = 0; i < count; i++) await fetch(target, {{signal: controller.signal}});
                console.log('done', count);
            }};
            __dekto.listen({{event() {{ burst(4000); }}, fatal() {{}}}});
            burst(200);
            "
        ),
        Some(host),
    ));
    let heap = |running: &mut Running| running.handle.collected_heap().unwrap().recv().unwrap();
    assert_eq!(running.settled(), ["done 200"]);
    let before = heap(&mut running).memory_used_size;
    running
        .handle
        .event(Event {
            node: dekto_core::NodeId::new(1).unwrap(),
            kind: dekto_core::EventKind::Press,
        })
        .unwrap();
    assert_eq!(running.settled(), ["done 4000"]);
    let after = heap(&mut running).memory_used_size;
    // Each settled fetch that its signal still held would keep a signal, its link and
    // its request: hundreds of bytes, so 4,000 of them would be well over this.
    assert!(after - before < 128 * 1024, "{before} -> {after}");
    running.stop();
}
