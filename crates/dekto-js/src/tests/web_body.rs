//! A response whose body is still coming, as `web/body.js` and `web/body-streams.js` give it
//! to an app: what asks native for bytes and when, `response.body`, `clone`, aborts and
//! failures after the head, and a response made from a stream. Each bundle runs in a session
//! whose host answers by hand, piece by piece. A test of who still holds a response is in
//! `session/http_calls/tests.rs`.

use super::http::fetching;
use super::web_streams::{POISON, heap_after};
use super::*;
use crate::http::tests::{ByHand, Told, head, last, more};
use crate::{HttpBody, HttpBusy, HttpHost, HttpReply, HttpTicket};
use dekto_core::http::{BodyDemand, HeadBody, HttpError, HttpRequest, MAX_RESPONSE_BYTES};

const NEXT: BodyDemand = BodyDemand::Next;
const REST: BodyDemand = BodyDemand::Rest;

/// `log(...values)`; `named(error)`, its name, message and code; `show(promise)`, which logs
/// what a promise settles with; `read(reader)`, which shows one read, a chunk as text.
const HELPERS: &str = r"
    const log = (...values) => console.log(values.join(' '));
    const named = (error) => error instanceof Error
        ? [error.name, error.code ?? error.message].join(' ') : `threw ${error}`;
    const thrown = (step) => { try { return step(); } catch (error) { return named(error); } };
    const show = (promise) => promise.then((value) => log(value), (error) => log(named(error)));
    const decoded = (chunk) => new TextDecoder().decode(chunk);
    const read = (reader) => show(reader.read()
        .then(({ value, done }) => done ? 'done' : decoded(value)));
    const controller = new AbortController();
    const signal = controller.signal;
";

/// A session that has run `setup`, whose presses run the functions in `steps` one after the
/// other.
fn stepping(setup: &str, steps: &str, host: &Arc<ByHand>) -> Running {
    Running::start(fetching(
        &format!(
            "{ACK} {HELPERS}
             const steps = [{steps}];
             __dekto.listen({{event() {{ steps.shift()(); }}, fatal() {{}}}});
             {setup}",
            ACK = super::http::ACK
        ),
        Some(host.clone()),
    ))
}

/// A session that fetched something and keeps what came, after `then` ran on it, as
/// `response`. Its presses run `steps`.
fn responded(then: &str, steps: &str) -> (Running, HttpBody, Arc<Told>) {
    let host = Arc::new(ByHand::default());
    let running = stepping(
        &format!(
            "let response;
             fetch(target, {{signal}}).then((given) => {{ response = given; {then} }});"
        ),
        steps,
        &host,
    );
    let (reply, told) = host.only();
    (running, reply.head(head(200)), told)
}

/// Runs the next step, and returns what is logged by the time nothing is left to do.
fn step(running: &mut Running) -> Vec<String> {
    running.press();
    running.settled()
}

/// Gives JS `part`, and returns what is logged by the time nothing is left to do.
fn give(
    running: &mut Running,
    body: &mut HttpBody,
    part: dekto_core::http::BodyPart,
) -> Vec<String> {
    body.part(part, Box::new(()));
    running.settled()
}

const NOTHING: [&str; 0] = [];

#[test]
fn fetch_resolves_at_the_head_and_text_then_asks_for_all_at_once() {
    let (mut running, mut body, told) = responded(
        "log(response.status, response.bodyUsed);",
        "() => { show(response.text()); log(response.bodyUsed); show(response.text()); }",
    );
    assert_eq!(running.settled(), ["200 false"]);
    assert_eq!(told.asks(), []);
    let consumed = "TypeError Body has already been consumed";
    assert_eq!(step(&mut running), ["true", consumed]);
    assert_eq!(told.asks(), [REST]);
    assert_eq!(
        give(&mut running, &mut body, last(b"all of it")),
        ["all of it"]
    );
    assert_eq!(told.asks(), []);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

#[test]
fn every_reading_method_waits_for_a_body_that_is_still_coming() {
    let host = Arc::new(ByHand::default());
    let mut running = stepping(
        "const get = () => fetch(target);
         show(get().then((response) => response.json()).then((value) => value.a));
         show(get().then((response) => response.arrayBuffer())
             .then((buffer) => [buffer instanceof ArrayBuffer, buffer.byteLength]));
         show(get().then((response) => response.bytes())
             .then((bytes) => [bytes instanceof Uint8Array, bytes.buffer.byteLength]));
         show(get().then((response) => response.json()));",
        "",
        &host,
    );
    let sent = host.sent();
    let contents: [&[u8]; 4] = [b"{\"a\":7}", b"abc", b"abcd", b"{"];
    let mut bodies: Vec<_> = sent
        .into_iter()
        .map(|(reply, told)| (reply.head(head(200)), told))
        .collect();
    assert_eq!(running.settled(), NOTHING);
    for ((body, told), content) in bodies.iter_mut().zip(contents) {
        assert_eq!(told.asks(), [REST]);
        body.part(last(content), Box::new(()));
    }
    let lines = running.settled();
    assert_eq!(lines[..3], ["7", "true,3", "true,4"]);
    assert!(lines[3].starts_with("SyntaxError"), "{lines:?}");
    running.stop();
}

/// The usual `if (!response.body)` costs no more than the stream object.
#[test]
fn looking_at_body_asks_for_nothing_and_text_still_asks_for_all_at_once() {
    let (mut running, mut body, told) = responded(
        "log(response.body instanceof ReadableStream, response.body === response.body,
             response.body.locked, response.bodyUsed);
         response.body.getReader().releaseLock();",
        "() => {
            show(response.text());
            log(response.body.locked, response.bodyUsed, thrown(() => response.body.getReader()));
        }",
    );
    assert_eq!(running.settled(), ["true true false false"]);
    assert_eq!(told.asks(), []);
    assert_eq!(
        step(&mut running),
        ["true true TypeError The stream is locked to a reader"]
    );
    assert_eq!(told.asks(), [REST]);
    assert_eq!(give(&mut running, &mut body, last(b"whole")), ["whole"]);
    running.stop();
}

#[test]
fn an_app_that_looks_at_no_stream_loads_no_stream_code() {
    let loads = "ReadableStream;";
    let idle = heap_after("");
    let streams = heap_after(loads) - idle;
    let after = |source: &str| {
        let host = Arc::new(ByHand::default());
        let mut running = Running::start(fetching(source, Some(host.clone())));
        host.only()
            .0
            .head(head(200))
            .part(last(b"{}"), Box::new(()));
        running.settled();
        let usage = running.handle.collected_heap().unwrap();
        let used = usage.recv_timeout(DEADLINE).unwrap().memory_used_size;
        running.stop();
        used - idle
    };
    let fetched = after(
        "fetch(target).then(async (response) => {
             response.clone; response.bodyUsed;
             try { new Response({}); } catch {}
             await response.text();
         });",
    );
    let looked = after("fetch(target).then((response) => { response.body; });");
    assert!(fetched < streams / 4, "{fetched} of {streams}");
    assert!(looked > streams, "{looked} of {streams}");
}

#[test]
fn a_stream_asks_for_one_part_at_a_time_and_only_for_a_read_that_waits() {
    let (mut running, mut body, told) = responded(
        "globalThis.reader = response.body.getReader(); log(response.bodyUsed);",
        "() => { for (let index = 0; index < 3; index++) read(reader); log(response.bodyUsed); },
         () => reader.read().then(({ value }) =>
             log(value.constructor.name, value.byteOffset, value.buffer.byteLength)),
         () => { read(reader); read(reader); reader.closed.then(() => log('closed')); }",
    );
    assert_eq!(running.settled(), ["false"]);
    assert_eq!(told.asks(), []);
    assert_eq!(step(&mut running), ["true"]);
    for piece in ["one", "two", "three"] {
        assert_eq!(told.asks(), [NEXT], "{piece}");
        assert_eq!(
            give(&mut running, &mut body, more(piece.as_bytes())),
            [piece]
        );
    }
    // Every read has its part, so there is nothing to ask for.
    assert_eq!(told.asks(), []);
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(told.asks(), [NEXT]);
    assert_eq!(
        give(&mut running, &mut body, more(b"four")),
        ["Uint8Array 0 4"]
    );
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(told.asks(), [NEXT]);
    // The last bytes and the end come together.
    assert_eq!(
        give(&mut running, &mut body, last(b"five")),
        ["closed", "five", "done"]
    );
    assert_eq!(told.asks(), []);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

#[test]
fn a_part_without_bytes_is_no_chunk() {
    let (mut running, mut body, told) = responded("read(response.body.getReader());", "");
    assert_eq!(running.settled(), NOTHING);
    assert_eq!(told.asks(), [NEXT]);
    assert_eq!(give(&mut running, &mut body, more(b"")), NOTHING);
    // The read still waits.
    assert_eq!(told.asks(), [NEXT]);
    assert_eq!(give(&mut running, &mut body, last(b"")), ["done"]);
    running.stop();
}

#[test]
fn a_body_that_has_arrived_streams_as_one_chunk_and_an_empty_one_as_none() {
    let reads = "const reader = response.body.getReader(); read(reader); read(reader);";
    for (content, expected) in [(&b"whole"[..], &["whole", "done"][..]), (b"", &["done"; 2])] {
        // Looked at before it arrived, and only after.
        for then in ["response.body;", ""] {
            let (mut running, mut body, told) = responded(then, &format!("() => {{ {reads} }}"));
            assert_eq!(running.settled(), NOTHING);
            assert_eq!(give(&mut running, &mut body, last(content)), NOTHING);
            assert_eq!(step(&mut running), expected);
            assert_eq!(told.asks(), []);
            running.stop();
            assert_eq!(told.cancels(), 0);
        }
    }
    let mut made = Running::start(fetching(
        &format!(
            "{HELPERS} const response = new Response('made'); {reads} log(response.bodyUsed);"
        ),
        None,
    ));
    assert_eq!(made.settled(), ["true", "made", "done"]);
    made.stop();
}

#[test]
fn a_body_that_is_read_or_locked_can_be_neither_read_again_nor_cloned() {
    let consumed = "TypeError Body has already been consumed";
    let locked = "TypeError The body is locked to a reader";
    let (mut running, mut body, _) = responded(
        "globalThis.reader = response.body.getReader();
         show(response.text()); log(thrown(() => response.clone())); log(response.bodyUsed);",
        "() => read(reader),
         () => {
             reader.releaseLock();
             show(response.json()); log(thrown(() => response.clone())); log(response.bodyUsed);
         }",
    );
    assert_eq!(running.settled(), [locked, "false", locked]);
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(give(&mut running, &mut body, more(b"a")), ["a"]);
    assert_eq!(step(&mut running), [consumed, "true", consumed]);
    running.stop();
}

#[test]
fn a_clone_and_its_response_each_get_the_whole_body_from_one_set_of_asks() {
    let (mut running, mut body, told) = responded(
        "globalThis.before = response.body;
         globalThis.copy = response.clone();
         log(before.locked, response.body === before, response.bodyUsed, copy.bodyUsed);",
        "() => { globalThis.reader = response.body.getReader(); read(reader); },
         () => show(copy.text()),
         () => read(reader)",
    );
    assert_eq!(running.settled(), ["true false false false"]);
    assert_eq!(told.asks(), []);
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(told.asks(), [NEXT]);
    assert_eq!(give(&mut running, &mut body, more(b"one ")), ["one "]);
    // The copy has the first part already, and waits for the next.
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(told.asks(), [NEXT]);
    assert_eq!(give(&mut running, &mut body, last(b"two")), ["one two"]);
    assert_eq!(step(&mut running), ["two"]);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

#[test]
fn a_clone_shares_no_bytes_with_its_response() {
    let (mut running, mut body, _) = responded(
        "const copy = response.clone();
         response.body.getReader().read().then(({ value }) => { value.fill(120); log(decoded(value)); })
             .then(() => show(copy.text()));",
        "",
    );
    assert_eq!(running.settled(), NOTHING);
    assert_eq!(give(&mut running, &mut body, last(b"abc")), ["xxx", "abc"]);
    running.stop();
}

/// The request goes on for the half that is left, and ends with the last of them.
#[test]
fn a_cloned_body_is_cancelled_once_both_halves_are() {
    let (mut running, _body, told) = responded(
        "globalThis.copy = response.clone();",
        "() => { void response.body.cancel('one'); }, () => show(copy.body.cancel('two'))",
    );
    assert_eq!(running.settled(), NOTHING);
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(told.cancels(), 0);
    assert_eq!(step(&mut running), [""]);
    assert_eq!(told.cancels(), 1);
    running.stop();
}

#[test]
fn a_cloned_body_is_collected_up_to_the_limit_of_a_response() {
    let half = vec![b'a'; MAX_RESPONSE_BYTES / 2];
    for over in [false, true] {
        let (mut running, mut body, told) = responded(
            "const copy = response.clone(); void copy.body.cancel();
             show(response.text().then((text) => text.length));",
            "",
        );
        assert_eq!(running.settled(), NOTHING);
        assert_eq!(give(&mut running, &mut body, more(&half)), NOTHING);
        if over {
            assert_eq!(give(&mut running, &mut body, more(&half)), NOTHING);
            let lines = give(&mut running, &mut body, more(b"a"));
            assert_eq!(lines, ["TypeError too_large"]);
            assert_eq!(told.cancels(), 1);
        } else {
            let lines = give(&mut running, &mut body, last(&half));
            assert_eq!(lines, [MAX_RESPONSE_BYTES.to_string()]);
            assert_eq!(told.cancels(), 0);
        }
        running.stop();
    }
}

/// With `signal.reason` itself, wherever the app is with the body.
#[test]
fn an_abort_before_the_body_ends_fails_what_waits_and_what_comes_after() {
    let abort = "() => { controller.abort('why'); log('aborted'); }";
    for (then, waiting, after, expected) in [
        (
            "",
            vec!["aborted"],
            "show(response.text())",
            vec!["threw why"],
        ),
        (
            "response.body;",
            vec!["aborted"],
            "read(response.body.getReader())",
            vec!["threw why"],
        ),
        (
            "",
            vec!["aborted"],
            "read(response.clone().body.getReader())",
            vec!["threw why"],
        ),
        (
            "show(response.text());",
            vec!["aborted", "threw why"],
            "log(response.bodyUsed)",
            vec!["true"],
        ),
        (
            "response.body; show(response.text());",
            vec!["aborted", "threw why"],
            "log(response.bodyUsed)",
            vec!["true"],
        ),
        (
            "globalThis.reader = response.body.getReader(); read(reader);
             reader.closed.catch((error) => log('closed', error));",
            vec!["aborted", "closed why", "threw why"],
            "read(reader)",
            vec!["threw why"],
        ),
        (
            "globalThis.copy = response.clone(); show(response.text());
             read(copy.body.getReader());",
            vec!["aborted", "threw why", "threw why"],
            "log(copy.bodyUsed)",
            vec!["true"],
        ),
        (
            "(async () => { for await (const chunk of response.body) log(chunk); })()
                 .catch((error) => log('loop', error));",
            vec!["aborted", "loop why"],
            "log(response.bodyUsed)",
            vec!["true"],
        ),
    ] {
        let (mut running, mut body, told) =
            responded(then, &format!("{abort}, () => {{ {after}; }}"));
        assert_eq!(running.settled(), NOTHING, "{then}");
        assert_eq!(told.cancels(), 0, "{then}");
        let mut lines = step(&mut running);
        lines.sort_unstable();
        let mut waiting = waiting;
        waiting.sort_unstable();
        assert_eq!(lines, waiting, "{then}");
        assert_eq!(told.cancels(), 1, "{then}");
        assert_eq!(step(&mut running), expected, "{then}");
        // What was on its way finds nobody.
        assert_eq!(give(&mut running, &mut body, last(b"late")), NOTHING);
        running.stop();
        assert_eq!(told.cancels(), 1, "{then}");
    }
}

#[test]
fn an_abort_after_the_body_arrived_changes_nothing() {
    for after in [
        "show(response.text())",
        "show(response.clone().text())",
        "read(response.body.getReader())",
    ] {
        let (mut running, mut body, told) = responded(
            "",
            &format!("() => {{ controller.abort(); {after}; log(signal.aborted); }}"),
        );
        assert_eq!(running.settled(), NOTHING);
        assert_eq!(give(&mut running, &mut body, last(b"kept")), NOTHING);
        assert_eq!(step(&mut running), ["true", "kept"], "{after}");
        running.stop();
        assert_eq!(told.cancels(), 0);
    }
}

/// A host that answers every request with a head whose body never comes.
#[derive(Default)]
struct HeadOnly {
    told: Arc<Told>,
    bodies: Mutex<Vec<HttpBody>>,
}

impl HttpHost for HeadOnly {
    fn submit(&self, _: HttpRequest, reply: HttpReply) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        self.bodies.lock().unwrap().push(reply.head(head(200)));
        Ok(Box::new(self.told.clone()))
    }
}

#[test]
fn a_timeout_signal_covers_the_body_as_well() -> TestResult {
    let host = Arc::new(HeadOnly::default());
    let (outputs, _) = manual_options(
        fetching(
            &format!(
                "{HELPERS} fetch(target, {{ signal: AbortSignal.timeout(50) }}).then((response) => {{
                     log('head', performance.now() < 50);
                     show(response.text().finally(() => log(performance.now() >= 50)));
                 }});"
            ),
            Some(host.clone()),
        ),
        vec![],
    )?;
    assert_eq!(
        console_text(&outputs),
        ["head true", "true", "TimeoutError 23"]
    );
    assert_eq!(host.told.cancels(), 1);
    Ok(())
}

/// Cancelling is what `for await` does when its loop is left early.
#[test]
fn giving_a_stream_up_cancels_the_request_at_once() {
    for (then, expected) in [
        (
            "const reader = response.body.getReader(); read(reader); show(reader.cancel('enough'));",
            vec!["", "done"],
        ),
        ("show(response.body.cancel());", vec![""]),
    ] {
        let (mut running, mut body, told) = responded(then, "() => log(response.bodyUsed)");
        let mut lines = running.settled();
        lines.sort_unstable();
        assert_eq!(lines, expected);
        assert_eq!(told.cancels(), 1);
        assert_eq!(give(&mut running, &mut body, more(b"late")), NOTHING);
        assert_eq!(step(&mut running), ["true"]);
        running.stop();
        assert_eq!(told.cancels(), 1);
    }
    let (mut running, mut body, told) = responded(
        "(async () => { for await (const chunk of response.body) { log(decoded(chunk)); break; } log('left'); })();",
        "",
    );
    assert_eq!(running.settled(), NOTHING);
    assert_eq!(
        give(&mut running, &mut body, more(b"first")),
        ["first", "left"]
    );
    assert_eq!(told.asks(), [NEXT]);
    assert_eq!(told.cancels(), 1);
    running.stop();

    // Nothing is left to cancel once the body is there.
    let (mut running, mut body, told) = responded("", "() => show(response.body.cancel())");
    assert_eq!(running.settled(), NOTHING);
    assert_eq!(give(&mut running, &mut body, last(b"here")), NOTHING);
    assert_eq!(step(&mut running), [""]);
    running.stop();
    assert_eq!(told.cancels(), 0);
}

#[test]
fn a_body_that_breaks_off_fails_as_fetch_did_however_it_is_read() {
    let error = HttpError::Protocol;
    let text = format!("true protocol Network request failed: {error} code ECONNRESET");
    let shown = "const fail = (promise) => promise.then(() => log('no error'), (error) =>
        log(error instanceof TypeError, error.code, error.message, Object.keys(error),
            error.cause?.code));";
    for (then, parts) in [
        ("fail(response.text());", 0),
        ("fail(response.body.getReader().read());", 0),
        ("fail(response.body.getReader().closed); response.body;", 0),
        (
            "fail((async () => { for await (const _ of response.body); })());",
            2,
        ),
        ("response.clone(); fail(response.text());", 1),
    ] {
        let (mut running, mut body, told) = responded(&format!("{shown} {then}"), "");
        assert_eq!(running.settled(), NOTHING);
        for _ in 0..parts {
            assert_eq!(give(&mut running, &mut body, more(b"a")), NOTHING);
        }
        body.fail(error);
        assert_eq!(running.settled(), [text.as_str()], "{then}");
        running.stop();
        assert_eq!(told.cancels(), 0);
    }
    // While nobody reads: the next one to try hears of it, and nothing is uncaught.
    for (then, after) in [
        ("", "response.text()"),
        ("", "response.clone().text()"),
        ("", "response.body.getReader().read()"),
        ("response.body;", "response.body.getReader().read()"),
        ("response.body;", "response.text()"),
    ] {
        let (running, body, _) = responded(then, &format!("() => {{ {shown} fail({after}); }}"));
        running.quiet();
        body.fail(error);
        let outputs = running.quiet();
        assert!(outputs.is_empty(), "{then} {after}: {outputs:?}");
        let mut running = running;
        assert_eq!(step(&mut running), [text.as_str()], "{then} {after}");
        running.stop();
    }
}

#[test]
fn a_response_that_can_have_no_body_gives_null_and_lets_its_connection_go() {
    for (method, status, follows) in [
        ("GET", 204, HeadBody::None),
        ("GET", 205, HeadBody::None),
        ("GET", 304, HeadBody::None),
        ("HEAD", 200, HeadBody::None),
        // A server may send what the status rules out.
        ("GET", 205, HeadBody::Follows),
    ] {
        let host = Arc::new(ByHand::default());
        let mut running = stepping(
            &format!(
                "let response; fetch(target, {{ method: '{method}', signal }}).then((given) => {{
                    response = given;
                    log(response.status, `${{response.body}}`, response.bodyUsed);
                }});"
            ),
            "async () => {
                controller.abort();
                const copy = response.clone();
                log(JSON.stringify(await response.text()), await response.text() === '',
                    response.bodyUsed, `${copy.body}`);
            }",
            &host,
        );
        let (reply, told) = host.only();
        let mut head = head(status);
        head.body = follows;
        let mut body = reply.head(head);
        assert_eq!(running.settled(), [format!("{status} null false")]);
        // Nothing is wanted of a body that native says follows, and the request of one that
        // does not is over in a moment: cancelling it would close a connection for nothing.
        let cancels = usize::from(follows == HeadBody::Follows);
        assert_eq!(told.cancels(), cancels, "{method} {status}");
        assert_eq!(told.asks(), []);
        assert_eq!(give(&mut running, &mut body, last(b"")), NOTHING);
        assert_eq!(step(&mut running), ["\"\" true false null"]);
        running.stop();
        assert_eq!(told.cancels(), cancels, "{method} {status}");
    }
}

#[test]
fn a_response_reads_the_stream_it_was_made_from() {
    let mut running = Running::start(fetching(
        &format!(
            "{HELPERS}
             const chunks = (...values) => ReadableStream.from(values);
             const bytes = (...values) => new Uint8Array(values);
             (async () => {{
                 const stream = chunks(bytes(0x61, 0xe2), bytes(), bytes(0x82, 0xac));
                 const made = new Response(stream, {{ status: 201 }});
                 log(made.body === stream, made.headers.get('content-type'), made.bodyUsed, made.status);
                 log(await made.text(), made.bodyUsed);
                 const twin = new Response(chunks(bytes(0x5b), bytes(0x31, 0x5d)));
                 const copy = twin.clone();
                 log(await twin.json(), (await copy.arrayBuffer()).byteLength);
                 await show(new Response(chunks()).text().then((text) => text.length));
                 for (const wrong of ['text', null, new ArrayBuffer(1), new Uint16Array(1)])
                     await show(new Response(chunks(wrong)).text());
                 await show(new Response(new ReadableStream({{ start(own) {{ own.error('mine'); }} }})).text());
                 const locked = chunks(); locked.getReader();
                 const read = chunks(bytes(1)), reader = read.getReader();
                 await reader.read(); reader.releaseLock();
                 for (const used of [locked, read]) log(thrown(() => new Response(used)));
                 // A pipe uses its source from the start, also while its sink takes nothing.
                 const piped = new Response(chunks(bytes(1)));
                 void piped.body.pipeTo(new WritableStream({{}}, {{ highWaterMark: 0 }}));
                 log(piped.bodyUsed);
                 log(thrown(() => new Response(chunks(), {{ status: 204 }})));
                 log(thrown(() => new Request(target, {{ method: 'POST', body: chunks(), duplex: 'half' }})));
             }})();"
        ),
        None,
    ));
    let chunk = "TypeError A body's chunks must be Uint8Arrays";
    assert_eq!(
        running.settled(),
        [
            "true  false 201",
            "a€ true",
            "1 3",
            "0",
            chunk,
            chunk,
            chunk,
            chunk,
            "threw mine",
            "TypeError The body is locked to a reader",
            "TypeError Body has already been consumed",
            "true",
            "TypeError A response with status 204 cannot have a body",
            "TypeError The body must be a string, an ArrayBuffer, an ArrayBufferView, a Blob, a FormData or URLSearchParams",
        ]
    );
    running.stop();
}

/// More than the engine's stack takes if each chunk were read from inside the one before.
#[test]
fn a_stream_with_a_long_queue_is_collected_whole() {
    let mut running = Running::start(fetching(
        &format!(
            "{HELPERS}
             show(new Response(new ReadableStream({{ start(own) {{
                 for (let index = 0; index < 50000; index++) own.enqueue(new Uint8Array([97]));
                 own.close();
             }} }})).text().then((text) => text.length));
             const endless = new ReadableStream({{
                 pull(own) {{ own.enqueue(new Uint8Array(1 << 20)); }},
                 cancel(reason) {{ log('cancelled', named(reason)); }},
             }});
             show(new Response(endless).text());"
        ),
        None,
    ));
    let mut lines = running.settled();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            "50000",
            "TypeError too_large",
            "cancelled TypeError too_large"
        ]
    );
    running.stop();
}

/// `body-streams.js` loads only after the bundle patched everything it could reach.
#[test]
fn patched_prototypes_and_globals_change_nothing_about_a_body() {
    let host = Arc::new(ByHand::default());
    let source = format!(
        r"{ACK} {POISON}
        const out = {{ __proto__: null, log: '' }};
        const say = (value) => {{ out.log += value + '|'; }};
        // The test's own `then` must not meet the constructor it poisons.
        const owned = (promise) =>
            defineProperty(promise, 'constructor', {{ __proto__: null, value: undefined }});
        const settle = (promise) => apply(then, owned(promise), [say, (error) => say(error)]);
        const decoder = new TextDecoder(), {{ decode }} = TextDecoder.prototype;
        const fetchOne = fetch, aborter = new AbortController(), {{ abort }} = AbortController.prototype;
        const {{ text, clone }} = Response.prototype;
        const bodyOf = getOwnPropertyDescriptor(Response.prototype, 'body').get;
        const usedOf = getOwnPropertyDescriptor(Response.prototype, 'bodyUsed').get;
        const options = {{ __proto__: null, signal: aborter.signal }};
        const {{ concat }} = String.prototype, StringPrototype = String.prototype;
        const asyncIterator = Symbol.asyncIterator;
        poisonAll([String.prototype, AbortController, AbortController.prototype, AbortSignal,
            AbortSignal.prototype, EventTarget, EventTarget.prototype, Response, Response.prototype,
            Request, Request.prototype, Headers, Headers.prototype, TextDecoder, TextDecoder.prototype,
            WeakRef, WeakRef.prototype, JSON,
            Object.getPrototypeOf(Uint8Array.prototype), Uint8Array, ArrayBuffer, ArrayBuffer.prototype],
        ['bytes', 'end', 'state', 'source', 'stream', 'used', 'token', 'signal', 'fail', 'broken',
            'read', 'whole', 'body', 'type', 'reader', 'controller', 'pull', 'cancel', 'start',
            'chunk', 'close', 'error', 'disturbed', 'size', 'constructor', '0', '1', '2'],
        ['Response', 'Request', 'Headers', 'AbortController', 'AbortSignal', 'TextDecoder', 'WeakRef',
            'Uint8Array', 'ArrayBuffer', 'String', 'fetch']);
        defineProperty(StringPrototype, 'concat', {{ __proto__: null, value: concat }});
        defineProperty(PromisePrototype, 'constructor', {{ __proto__: null, get: poison }});
        let given = [];
        const step = () => {{
            settle(apply(text, given[0], []));
            const copy = apply(clone, given[1], []);
            settle(apply(text, given[1], []));
            settle(apply(text, copy, []));
            settle(apply(text, given[3], []));
            say(apply(usedOf, given[2], []));
        }};
        let count = 0;
        __dekto.listen({{ __proto__: null, event() {{
            if (count === 1) apply(abort, aborter, ['why']);
            else if (count === 2) write(out.log);
            else step();
            count++;
        }}, fatal() {{}} }});
        for (let index = 0; index < 4; index++)
            apply(then, owned(fetchOne(target, index === 3 ? options : undefined)),
                [(response) => {{ given[index] = response; }}, say]);
        ",
        ACK = super::http::ACK
    );
    let mut running = Running::start(fetching(&source, Some(host.clone())));
    let sent = host.sent();
    assert_eq!(sent.len(), 4);
    let mut bodies: Vec<_> = sent
        .into_iter()
        .map(|(reply, told)| (reply.head(head(200)), told))
        .collect();
    assert_eq!(running.settled(), NOTHING);
    assert_eq!(step(&mut running), NOTHING);
    for (index, asks) in [
        (0, vec![REST]),
        (1, vec![NEXT]),
        (2, vec![]),
        (3, vec![REST]),
    ] {
        assert_eq!(bodies[index].1.asks(), asks, "{index}");
    }
    assert_eq!(give(&mut running, &mut bodies[0].0, last(b"fast")), NOTHING);
    assert_eq!(give(&mut running, &mut bodies[1].0, more(b"cl")), NOTHING);
    assert_eq!(give(&mut running, &mut bodies[1].0, last(b"one")), NOTHING);
    assert_eq!(step(&mut running), NOTHING);
    assert_eq!(bodies[3].1.cancels(), 1);
    assert_eq!(step(&mut running), ["false|fast|clone|clone|why|"]);
    running.stop();
}
