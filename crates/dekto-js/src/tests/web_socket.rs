//! `WebSocket`, `MessageEvent` and `CloseEvent` (`web/socket.js`) in a running session, against
//! a client the test plays by hand: what the constructor takes and refuses, the events and the
//! state at each, `send`, `bufferedAmount`, `close` and the handlers. What native does with the
//! calls is in `socket.rs`; the real client is tested in `dekto-runner`.
use super::web_globals::{bundle, logged, shapes};
use super::*;
use crate::socket::tests::{ByHand, Opened, binary, closed, text};
use crate::{NativeSockets, SocketEvents};
use dekto_core::http::{HttpError, MAX_REQUEST_HEADERS, MAX_URL_BYTES};
use dekto_core::socket::{
    MAX_CLOSE_REASON_BYTES, MAX_MESSAGE_BYTES, MAX_SOCKETS, MessageData, SocketEnd,
};
use serde_json::{Value as Json, json};

/// `watch(socket, name)` logs every event of `socket` with its state at that moment.
const WATCH: &str = "
    const shown = data => data instanceof ArrayBuffer
        ? ['buffer', ...new Uint8Array(data)] : data;
    const watch = (socket, name = 'ws') => {
        for (const type of ['open', 'message', 'error', 'close'])
            socket.addEventListener(type, event => log([name, type, socket.readyState,
                ...(type === 'open' ? [socket.protocol] : []),
                ...(type === 'message' ? [shown(event.data)] : []),
                ...(type === 'error' ? [event.code, event.message] : []),
                ...(type === 'close' ? [event.wasClean, event.code, event.reason] : [])]));
        return socket;
    };
";

/// A session that ran `source` after the helpers, and its client.
fn start(source: &str) -> (Running, Arc<ByHand>) {
    let host = Arc::new(ByHand::default());
    let running = Running::start(Options {
        sockets: NativeSockets::new(host.clone()),
        ..options(&bundle(&format!("{WATCH}{source}")))
    });
    (running, host)
}

/// What the session has logged since the last call, once it is quiescent. No exception may
/// have reached the embedder by then.
fn lines(running: &mut Running) -> Vec<Json> {
    let outputs = running.quiet();
    for output in &outputs {
        if let Output::Exception { message, .. } = output {
            panic!("uncaught: {message}");
        }
    }
    let mut lines = std::mem::take(&mut running.evaluated);
    lines.extend(console_text(&outputs).iter().map(ToString::to_string));
    lines
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// What `source` logs while it runs, with a client that accepts every socket.
fn logs(source: &str) -> Vec<Json> {
    let (mut running, _host) = start(source);
    let lines = lines(&mut running);
    running.stop();
    lines
}

fn send(events: &mut SocketEvents, message: &str) {
    events.message(text(message), Box::new(()));
}

#[test]
fn the_socket_globals_have_the_standard_shape() -> TestResult {
    let shapes = shapes("[WebSocket, MessageEvent, CloseEvent].map(type => type.name)")?;
    let tag = |name| json!({ "value": name, "writable": false, "enumerable": false, "configurable": true });
    let states = json!({
        "CONNECTING": "constant", "OPEN": "constant", "CLOSING": "constant", "CLOSED": "constant",
    });
    let socket = &shapes["WebSocket"];
    assert_eq!(socket["length"], 1);
    assert_eq!(socket["statics"], states);
    assert_eq!(
        socket["enumerable"],
        json!(["CONNECTING", "OPEN", "CLOSING", "CLOSED"])
    );
    assert_eq!(socket["tag"], tag("WebSocket"));
    let mut members = states;
    for (name, member) in [
        ("url", json!("get")),
        ("readyState", json!("get")),
        ("bufferedAmount", json!("get")),
        ("extensions", json!("get")),
        ("protocol", json!("get")),
        ("binaryType", json!("get/set")),
        ("onopen", json!("get/set")),
        ("onmessage", json!("get/set")),
        ("onerror", json!("get/set")),
        ("onclose", json!("get/set")),
        ("send", json!(1)),
        ("close", json!(0)),
    ] {
        members[name] = member;
    }
    assert_eq!(socket["members"], members);
    for (name, members) in [
        (
            "MessageEvent",
            json!({ "data": "get", "origin": "get", "lastEventId": "get", "source": "get", "ports": "get" }),
        ),
        (
            "CloseEvent",
            json!({ "wasClean": "get", "code": "get", "reason": "get" }),
        ),
    ] {
        assert_eq!(shapes[name]["length"], 1, "{name}");
        assert_eq!(shapes[name]["members"], members, "{name}");
        assert_eq!(shapes[name]["statics"], json!({}), "{name}");
        assert_eq!(shapes[name]["tag"], tag(name), "{name}");
    }
    Ok(())
}

#[test]
fn reading_one_socket_global_loads_all_three_and_a_mock_wins_without_loading() {
    let logged = logs(
        "const kinds = () => ['WebSocket', 'MessageEvent', 'CloseEvent'].map(name => {
             const found = Object.getOwnPropertyDescriptor(globalThis, name);
             return found === undefined ? 'none' : 'value' in found ? 'data' : 'accessor';
         });
         log(kinds());
         globalThis.WebSocket = class Mock {};
         log([kinds(), WebSocket.name]);
         CloseEvent;
         log([kinds(), WebSocket.name, Object.getPrototypeOf(MessageEvent) === Event]);",
    );
    assert_eq!(
        logged,
        [
            json!(["accessor", "accessor", "accessor"]),
            json!([["data", "accessor", "accessor"], "Mock"]),
            json!([["data", "data", "data"], "Mock", true]),
        ]
    );
}

#[test]
fn a_connection_is_the_standards_events_with_its_state_at_each() {
    let (mut running, host) = start(
        "const socket = watch(new WebSocket('wss://example.test/chat?room=1', ['v1', 'v2']));
         socket.binaryType = 'arraybuffer';
         log([socket.url, socket.readyState, socket.protocol, socket.extensions, socket.bufferedAmount]);
         const events = [];
         for (const type of ['open', 'message', 'close']) socket.addEventListener(type, event => {
             events.push([event.constructor.name, event.isTrusted, event.target === socket,
                 event.bubbles, event.cancelable]);
             if (type === 'message') events.push([event.origin, event.lastEventId, event.source,
                 event.ports.length, Object.isFrozen(event.ports), event.ports === event.ports]);
             if (type === 'close') { log(events); log([socket.protocol, socket.url]); }
         });",
    );
    assert_eq!(
        lines(&mut running),
        [json!(["wss://example.test/chat?room=1", 0, "", "", 0])]
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(Some("v2".into()));
    send(&mut events, "h\u{e9}");
    events.message(binary(2), Box::new(()));
    events.closed(closed(4001, "done"));
    let event = |name| json!([name, true, true, false, false]);
    let message = json!(["wss://example.test", "", null, 0, true, true]);
    assert_eq!(
        lines(&mut running),
        [
            json!(["ws", "open", 1, "v2"]),
            json!(["ws", "message", 1, "h\u{e9}"]),
            json!(["ws", "message", 1, ["buffer", 7, 7]]),
            json!(["ws", "close", 3, true, 4001, "done"]),
            json!([
                event("Event"),
                event("MessageEvent"),
                message,
                event("MessageEvent"),
                message,
                event("CloseEvent")
            ]),
            json!(["v2", "wss://example.test/chat?room=1"]),
        ]
    );
    assert_eq!(told.closes(), []);
    running.stop();
}

/// The client's and native's own refusals come as the same two events.
#[test]
fn a_failure_is_an_error_with_a_code_and_then_a_close() {
    let (mut running, host) = start(
        "watch(new WebSocket('wss://secret.test/?key=1')).addEventListener('error', event =>
             log([event.constructor.name, event.isTrusted, Object.keys(event).sort()]));",
    );
    host.only()
        .events
        .closed(SocketEnd::Failed(HttpError::Protocol));
    let words =
        "WebSocket failed: the server did not agree to the WebSocket, or broke its protocol";
    assert_eq!(
        lines(&mut running),
        [
            json!(["ws", "error", 3, "protocol", words]),
            json!(["Event", true, ["code", "message"]]),
            json!(["ws", "close", 3, false, 1006, ""]),
        ]
    );
    running.stop();
}

#[test]
fn a_socket_that_native_refuses_fails_after_the_constructor_returned() {
    let expected = |code: &str, words: &str| {
        [
            json!([0, "after"]),
            json!(["ws", "error", 3, code, format!("WebSocket failed: {words}")]),
            json!(["ws", "close", 3, false, 1006, ""]),
        ]
    };
    let source = "const socket = watch(new WebSocket('wss://example.test/'));
         log([socket.readyState, 'after']);";
    let host = Arc::new(ByHand::default());
    host.refuses.store(true, Ordering::SeqCst);
    let mut refused = Running::start(Options {
        sockets: NativeSockets::new(host),
        ..options(&bundle(&format!("{WATCH}{source}")))
    });
    assert_eq!(
        lines(&mut refused),
        expected("busy", "too many WebSockets are open")
    );
    refused.stop();
    let mut without = Running::start(options(&bundle(&format!("{WATCH}{source}"))));
    assert_eq!(
        lines(&mut without),
        expected("unavailable", "networking is unavailable")
    );
    without.stop();
}

#[test]
fn closing_a_socket_that_native_refused_leaves_its_two_events() {
    let logged = logs(&format!(
        "const open = Array.from({{ length: {MAX_SOCKETS} }}, () => new WebSocket('wss://example.test/'));
         const socket = watch(new WebSocket('wss://example.test/'));
         log(thrown(() => socket.send('early')));
         socket.close();
         socket.send('four');
         log([socket.readyState, socket.bufferedAmount]);
         socket.onclose = () => log([socket.bufferedAmount, open[0].readyState]);"
    ));
    assert_eq!(
        logged,
        [
            json!("InvalidStateError: The WebSocket is not open yet"),
            json!([2, 4]),
            json!([
                "ws",
                "error",
                3,
                "busy",
                "WebSocket failed: too many WebSockets are open"
            ]),
            json!(["ws", "close", 3, false, 1006, ""]),
            json!([4, 0]),
        ]
    );
}

#[test]
fn the_constructor_throws_at_once_for_what_can_never_connect() {
    let syntax = "SyntaxError";
    let calls = [
        ("", "TypeError"),
        ("''", syntax),
        ("'/relative'", syntax),
        ("'wss://'", syntax),
        ("'ftp://example.test/'", syntax),
        ("'about:blank'", syntax),
        ("'wss://example.test/#'", syntax),
        ("'wss://example.test/#part'", syntax),
        (
            &format!("'wss://example.test/'.padEnd({}, 'a')", MAX_URL_BYTES + 1),
            syntax,
        ),
        ("Symbol()", "TypeError"),
        ("url, ''", syntax),
        ("url, 'a b'", syntax),
        ("url, 'a,b'", syntax),
        ("url, 'é'", syntax),
        ("url, ['a', 'a']", syntax),
        ("url, ['a', 'A']", syntax),
        ("url, ['a', '']", syntax),
        ("url, Symbol()", "TypeError"),
        ("url, [Symbol()]", "TypeError"),
        ("url, { protocols: ['a', 'a'] }", syntax),
        ("url, { protocols: 'a b' }", syntax),
        ("url, { headers: null }", "TypeError"),
        ("url, { headers: 7 }", "TypeError"),
        ("url, { headers: { 'a b': '1' } }", "TypeError"),
        ("url, { headers: { a: '1\\n2' } }", "TypeError"),
        ("url, { headers: { a: '€' } }", "TypeError"),
        ("url, { headers: [['a']] }", "TypeError"),
        (
            "url, { get headers() { throw new RangeError('mine'); } }",
            "RangeError",
        ),
    ];
    let attempts: Vec<String> = calls
        .iter()
        .map(|(arguments, _)| format!("attempt(() => new WebSocket({arguments}));"))
        .collect();
    let (mut running, host) = start(&format!(
        "const url = 'wss://example.test/?key=secret';
         const attempt = call => {{ try {{ call(); log('opened'); }} catch (error) {{
             log([error.name, error instanceof DOMException, /secret/.test(error.message)]); }} }};
         {}",
        attempts.join("\n")
    ));
    let logged = lines(&mut running);
    assert_eq!(logged.len(), calls.len());
    for ((arguments, name), line) in calls.iter().zip(logged) {
        assert_eq!(line, json!([name, *name == syntax, false]), "{arguments}");
    }
    assert_eq!(host.opened().len(), 0);
    running.stop();
}

#[test]
fn the_constructor_calls_for_no_new_and_takes_no_third_argument() {
    let (mut running, host) = start(
        "log(thrown(() => WebSocket('wss://example.test/')).split(':')[0]);
         new WebSocket('wss://example.test/', [], { headers: { a: '1' } });",
    );
    assert_eq!(lines(&mut running), [json!("TypeError")]);
    assert_eq!(host.only().request.headers().iter().count(), 0);
    running.stop();
}

/// The names and values of headers.
type Pairs<'a> = &'a [(&'a str, &'a str)];

/// The address and everything the second argument can be, as the client is asked for them.
#[test]
fn the_address_the_protocols_and_the_headers_reach_the_client() {
    let headers = "{ Authorization: 'Bearer k', 'X-One': 'é' }";
    let sent = [("authorization", "Bearer k"), ("x-one", "\u{e9}")].as_slice();
    let cases: [(&str, &str, &[&str], Pairs<'_>); 18] = [
        ("'WSS://Example.test'", "wss://example.test/", &[], &[]),
        (
            "'https://example.test:8443/a b?c'",
            "wss://example.test:8443/a%20b?c",
            &[],
            &[],
        ),
        ("'http://127.0.0.1:80/'", "ws://127.0.0.1/", &[], &[]),
        (
            "new URL('ws://localhost:81/')",
            "ws://localhost:81/",
            &[],
            &[],
        ),
        ("url, undefined", "wss://a.test/", &[], &[]),
        ("url, null", "wss://a.test/", &[], &[]),
        ("url, []", "wss://a.test/", &[], &[]),
        ("url, 'chat'", "wss://a.test/", &["chat"], &[]),
        ("url, 7", "wss://a.test/", &["7"], &[]),
        ("url, ['b', 'a']", "wss://a.test/", &["b", "a"], &[]),
        (
            "url, new Set(['b', 'a'])",
            "wss://a.test/",
            &["b", "a"],
            &[],
        ),
        ("url, {}", "wss://a.test/", &[], &[]),
        (
            "url, { protocols: undefined, headers: undefined }",
            "wss://a.test/",
            &[],
            &[],
        ),
        (
            "url, { protocols: null, perMessageDeflate: false }",
            "wss://a.test/",
            &[],
            &[],
        ),
        (
            "url, { protocols: 'chat' }",
            "wss://a.test/",
            &["chat"],
            &[],
        ),
        (
            &format!("url, {{ protocols: ['a', 'b'], headers: {headers} }}"),
            "wss://a.test/",
            &["a", "b"],
            sent,
        ),
        (
            &format!("url, {{ headers: new Headers({headers}) }}"),
            "wss://a.test/",
            &[],
            sent,
        ),
        // Fetch's rules: one line for each value, and the connection's own names left out, in
        // any letter case.
        (
            "url, { headers: [['X-One', ' 1 '], ['sec-websocket-KEY', 'k'], ['HOST', 'b.test'],
                 ['Sec-WebSocket-Protocol', 'p'], ['Upgrade', 'h2c'], ['x-one', '2'],
                 ['Sec-WebSocket-Version', '8'], ['Sec-WebSocket-Extensions', 'e'],
                 ['CONNECTION', 'close'], ['sec-websocket-accept', 'a']] }",
            "wss://a.test/",
            &[],
            &[("x-one", "1"), ("x-one", "2")],
        ),
    ];
    for (arguments, url, protocols, headers) in cases {
        let (mut running, host) = start(&format!(
            "const url = 'wss://a.test/'; log(new WebSocket({arguments}).url);"
        ));
        assert_eq!(lines(&mut running), [json!(url)], "{arguments}");
        let request = host.only().request;
        assert_eq!(request.url().as_str(), url, "{arguments}");
        assert_eq!(
            request.protocols().iter().collect::<Vec<_>>(),
            protocols,
            "{arguments}"
        );
        let found: Vec<(String, String)> = request
            .headers()
            .iter()
            .map(|header| {
                let value = header.value.as_bytes().iter().map(|&byte| char::from(byte));
                (header.name.as_str().to_owned(), value.collect())
            })
            .collect();
        let found: Vec<(&str, &str)> = found
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(found, headers, "{arguments}");
        running.stop();
    }
}

/// More than the limit is no mistake in one argument, so it is told as fetch tells it.
#[test]
fn too_many_headers_fail_the_socket_with_a_code() {
    let logged = logs(&format!(
        "const headers = Array.from({{ length: {} }}, (_, index) => ['x-' + index, '1']);
         watch(new WebSocket('wss://example.test/', {{ headers }}));",
        MAX_REQUEST_HEADERS + 1
    ));
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert_eq!(logged[0][3], "too_large");
    assert_eq!(logged[1], json!(["ws", "close", 3, false, 1006, ""]));
}

#[test]
fn the_second_argument_is_read_once_and_in_order() {
    let logged = logs(
        "const order = [];
         const read = (name, value) => ({ get() { order.push(name); return value; } });
         const names = Object.defineProperties({}, {
             [Symbol.iterator]: read('inner iterator', function* () { order.push('run'); yield 'a'; }) });
         new WebSocket('wss://a.test/', Object.defineProperties({}, {
             protocols: read('protocols', names), headers: read('headers', undefined),
             [Symbol.iterator]: read('iterator', undefined) }));
         log(order);",
    );
    assert_eq!(
        logged,
        [json!([
            "iterator",
            "headers",
            "protocols",
            "inner iterator",
            "run"
        ])]
    );
}

#[test]
fn send_takes_text_buffers_views_and_blobs_as_they_are_at_the_call() {
    let (mut running, host) = start(
        r"const socket = new WebSocket('wss://example.test/');
         socket.onopen = () => {
             const bytes = new Uint8Array([1, 2, 3, 4, 5, 6]);
             const gone = new ArrayBuffer(4), view = new Uint8Array(gone), data = new DataView(gone);
             gone.transfer();
             const short = new ArrayBuffer(8, { maxByteLength: 8 });
             const beyond = new DataView(short, 4, 4), tracking = new Uint8Array(short);
             short.resize(2);
             for (const message of ['é', 'a\ud800', '', 7, null, undefined, { toString: () => 'own' }, [1, 2],
                     bytes.buffer, bytes.subarray(1, 3), new Uint16Array(bytes.buffer, 2, 1),
                     new DataView(bytes.buffer, 4), new BigInt64Array(1), new ArrayBuffer(0),
                     new Blob(['b', 'lob']), new File(['file'], 'name'), gone, view, data, beyond, tracking])
                 socket.send(message);
             bytes.fill(9);
             log([thrown(() => socket.send()), thrown(() => socket.send(Symbol()))]);
             const shared = new SharedArrayBuffer(2);
             for (const message of [shared, new Uint8Array(shared), new DataView(shared)])
                 log(thrown(() => socket.send(message)));
         };",
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    let shared = json!("TypeError: A SharedArrayBuffer cannot be sent");
    assert_eq!(
        lines(&mut running),
        [
            json!([
                "TypeError: send requires 1 argument, but only 0 present",
                "TypeError: cannot convert symbol to string"
            ]),
            shared.clone(),
            shared.clone(),
            shared
        ]
    );
    let text = |text: &str| MessageData::Text(text.into());
    let bytes = |bytes: &[u8]| MessageData::Binary(bytes.into());
    assert_eq!(
        told.sent(),
        [
            text("\u{e9}"),
            text("a\u{fffd}"),
            text(""),
            text("7"),
            text("null"),
            text("undefined"),
            text("own"),
            text("1,2"),
            bytes(&[1, 2, 3, 4, 5, 6]),
            bytes(&[2, 3]),
            bytes(&[3, 4]),
            bytes(&[5, 6]),
            bytes(&[0; 8]),
            bytes(&[]),
            bytes(b"blob"),
            bytes(b"file"),
            bytes(&[]),
            bytes(&[]),
            bytes(&[]),
            bytes(&[]),
            bytes(&[0, 0]),
        ]
    );
    running.stop();
}

#[test]
fn send_depends_on_the_state_and_after_the_close_only_counts() {
    let (mut running, host) = start(
        "const socket = new WebSocket('wss://example.test/');
         log(thrown(() => socket.send('early')));
         // The message is converted first.
         log(thrown(() => socket.send(Symbol())));
         socket.onopen = () => {
             socket.send('one');
             socket.close();
             socket.send('four');
             log([socket.readyState, socket.bufferedAmount]);
         };
         socket.onclose = () => {
             log([socket.readyState, socket.bufferedAmount]);
             socket.send(new Uint8Array(5));
             socket.send('é');
             log(socket.bufferedAmount);
         };",
    );
    assert_eq!(
        lines(&mut running),
        [
            json!("InvalidStateError: The WebSocket is not open yet"),
            json!("TypeError: cannot convert symbol to string"),
        ]
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    assert_eq!(lines(&mut running), [json!([2, 7])]);
    // The client drops what comes after the close; it is told of it to count it.
    assert_eq!(
        told.sent(),
        [
            MessageData::Text("one".into()),
            MessageData::Text("four".into())
        ]
    );
    told.buffered.store(4, Ordering::SeqCst);
    events.closed(closed(1000, ""));
    assert_eq!(lines(&mut running), [json!([3, 4]), json!(11)]);
    assert_eq!(told.sent(), []);
    running.stop();
}

#[test]
fn a_message_over_the_limit_throws_and_the_socket_goes_on() {
    let (mut running, host) = start(&format!(
        "const socket = watch(new WebSocket('wss://example.test/'));
         socket.onopen = () => {{
             for (const message of ['a'.repeat({over}), new ArrayBuffer({over}), new Blob([new Uint8Array({over})])])
                 try {{ socket.send(message); }}
                 catch (error) {{ log([error.name, error.code, error.message]); }}
             log([socket.readyState, socket.bufferedAmount]);
         }};",
        over = MAX_MESSAGE_BYTES + 1
    ));
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    let refused = json!(["TypeError", "too_large", "The message is too large to send"]);
    assert_eq!(
        lines(&mut running),
        [
            json!(["ws", "open", 1, ""]),
            refused.clone(),
            refused.clone(),
            refused,
            json!([1, 0]),
        ]
    );
    assert_eq!(told.sent(), []);
    running.stop();
}

#[test]
fn the_buffered_amount_changes_only_between_tasks_and_with_each_send() {
    let (mut running, host) = start(
        "const socket = new WebSocket('wss://example.test/');
         const amounts = [];
         socket.onopen = () => {
             amounts.push(socket.bufferedAmount);
             socket.send('four');
             amounts.push(socket.bufferedAmount);
             // The client has 100 by now, as each of its answers here says.
             amounts.push(socket.bufferedAmount);
             socket.send(new Uint8Array(6));
             amounts.push(socket.bufferedAmount);
             log(amounts);
         };
         socket.onmessage = () => log(socket.bufferedAmount);",
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    told.buffered.store(100, Ordering::SeqCst);
    events.open(None);
    assert_eq!(lines(&mut running), [json!([100, 104, 104, 110])]);
    told.buffered.store(3, Ordering::SeqCst);
    send(&mut events, "x");
    assert_eq!(lines(&mut running), [json!(3)]);
    running.stop();
}

#[test]
fn close_checks_its_arguments_whatever_the_state() {
    let invalid = "InvalidAccessError";
    let syntax = "SyntaxError";
    let refused = [
        ("null", invalid),
        ("0", invalid),
        ("500", invalid),
        ("999", invalid),
        ("999.4", invalid),
        ("1001", invalid),
        ("1005", invalid),
        ("2999", invalid),
        ("5000", invalid),
        ("66536", invalid),
        ("-1", invalid),
        ("NaN", invalid),
        ("'string'", invalid),
        ("{}", invalid),
        ("1n", "TypeError"),
        ("Symbol()", "TypeError"),
        ("1000, Symbol()", "TypeError"),
        (
            &format!("1000, 'a'.repeat({})", MAX_CLOSE_REASON_BYTES + 1),
            syntax,
        ),
        (
            &format!("undefined, 'é'.repeat({})", MAX_CLOSE_REASON_BYTES / 2 + 1),
            syntax,
        ),
        // The code is checked first.
        (
            &format!("0, 'a'.repeat({})", MAX_CLOSE_REASON_BYTES + 1),
            invalid,
        ),
    ];
    let attempts: Vec<String> = refused
        .iter()
        .map(|(arguments, _)| {
            format!("log(thrown(() => socket.close({arguments})).split(':')[0]);")
        })
        .collect();
    let (mut running, host) = start(&format!(
        "const socket = new WebSocket('wss://example.test/');
         const attempts = () => {{ {} log(socket.readyState); }};
         attempts();
         socket.onopen = attempts;
         socket.onclose = attempts;",
        attempts.join("\n")
    ));
    let expected = |state: u8| {
        let mut names: Vec<Json> = refused.iter().map(|(_, name)| json!(name)).collect();
        names.push(json!(state));
        names
    };
    assert_eq!(lines(&mut running), expected(0));
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    assert_eq!(lines(&mut running), expected(1));
    events.closed(closed(1000, ""));
    assert_eq!(lines(&mut running), expected(3));
    assert_eq!(told.closes(), []);
    running.stop();
}

#[test]
fn close_tells_the_client_once_and_the_end_is_the_servers() {
    let fits = "a".repeat(MAX_CLOSE_REASON_BYTES);
    let cases = [
        ("", None),
        ("undefined", None),
        ("undefined, undefined", None),
        ("undefined, ''", None),
        // A reason needs a code.
        ("undefined, 'why'", Some((1000, "why".to_owned()))),
        ("1000", Some((1000, String::new()))),
        ("'3000', 7", Some((3000, "7".into()))),
        ("999.5", Some((1000, String::new()))),
        ("1000.5", Some((1000, String::new()))),
        ("3000.5", Some((3000, String::new()))),
        ("3001.5", Some((3002, String::new()))),
        ("4999, '\\ud800'", Some((4999, "\u{fffd}".into()))),
        (&format!("4000, '{fits}'"), Some((4000, fits.clone()))),
    ];
    for (arguments, close) in cases {
        let (mut running, host) = start(&format!(
            "const socket = watch(new WebSocket('wss://example.test/'));
             socket.onopen = () => {{
                 socket.close({arguments});
                 log(socket.readyState);
                 socket.close(4321, 'again');
             }};"
        ));
        let Opened {
            mut events, told, ..
        } = host.only();
        events.open(None);
        assert_eq!(
            lines(&mut running),
            [json!(["ws", "open", 1, ""]), json!(2)],
            "{arguments}"
        );
        assert_eq!(told.closes(), [close], "{arguments}");
        events.closed(closed(4002, "server"));
        assert_eq!(
            lines(&mut running),
            [json!(["ws", "close", 3, true, 4002, "server"])],
            "{arguments}"
        );
        running.stop();
        assert_eq!(told.closes(), [], "{arguments}");
    }
}

/// Between two events that were already on their way, and between two listeners of one.
#[test]
fn nothing_but_the_end_follows_a_close_in_a_handler() {
    let host = Arc::new(ByHand::default());
    let source = "const socket = watch(new WebSocket('wss://example.test/'));
         socket.addEventListener('message', event => {
             if (event.data !== 'two') return;
             socket.close();
             log(socket.readyState);
         });
         socket.addEventListener('message', event => log(['second listener', event.data]));
         socket.addEventListener('open', () => console.log('hold'));";
    let (mut running, release) = Running::holding(
        Options {
            sockets: NativeSockets::new(host.clone()),
            ..options(&bundle(&format!("{WATCH}{source}")))
        },
        |output| matches!(output, Output::Console { text, .. } if text == "hold"),
    );
    // JS is held in the first event, so everything else waits before it takes any of it.
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    for message in ["one", "two", "three", "four"] {
        send(&mut events, message);
    }
    events.closed(closed(1000, ""));
    release.send(()).unwrap();
    let logged: Vec<Json> = running
        .settled()
        .iter()
        .filter(|line| *line != "hold")
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        logged,
        [
            json!(["ws", "open", 1, ""]),
            json!(["ws", "message", 1, "one"]),
            json!(["second listener", "one"]),
            json!(["ws", "message", 1, "two"]),
            json!(2),
            // As for any event, the listeners that are left still get this one.
            json!(["second listener", "two"]),
            json!(["ws", "close", 3, true, 1000, ""]),
        ]
    );
    assert_eq!(told.closes(), [None]);
    running.stop();
}

#[test]
fn closing_before_it_is_open_fails_the_socket() {
    let (mut running, host) = start(
        "const socket = watch(new WebSocket('wss://example.test/'));
         socket.close(4000, 'changed my mind');
         log(socket.readyState);",
    );
    assert_eq!(lines(&mut running), [json!(2)]);
    let Opened {
        mut events, told, ..
    } = host.only();
    assert_eq!(told.closes(), [Some((4000, "changed my mind".into()))]);
    // The client may have been about to say it.
    events.open(None);
    events.closed(SocketEnd::Failed(HttpError::Stopped));
    assert_eq!(
        lines(&mut running),
        [
            json!([
                "ws",
                "error",
                3,
                "stopped",
                "WebSocket failed: it was closed before it was open"
            ]),
            json!(["ws", "close", 3, false, 1006, ""]),
        ]
    );
    running.stop();
}

#[test]
fn binary_messages_come_as_the_binary_type_says_at_that_moment() {
    let (mut running, host) = start(
        "const socket = new WebSocket('wss://example.test/');
         const types = [socket.binaryType];
         for (const type of ['arraybuffer', 'ArrayBuffer', 'bytes', '', null, undefined, 'blob']) {
             socket.binaryType = type;
             types.push(socket.binaryType);
         }
         log(types);
         socket.onmessage = async ({ data }) => {
             socket.binaryType = 'arraybuffer';
             if (data instanceof Blob) log(['blob', data.type, ...await data.bytes()]);
             else log([data.constructor.name, data.byteLength]);
         };",
    );
    let set = "arraybuffer";
    assert_eq!(
        lines(&mut running),
        [json!(["blob", set, set, set, set, set, set, "blob"])]
    );
    let mut events = host.only().events;
    events.open(None);
    events.message(binary(2), Box::new(()));
    assert_eq!(lines(&mut running), [json!(["blob", "", 7, 7])]);
    events.message(binary(3), Box::new(()));
    assert_eq!(lines(&mut running), [json!(["ArrayBuffer", 3])]);
    running.stop();
}

#[test]
fn handlers_and_listeners_run_in_the_order_they_were_set() {
    let (mut running, host) = start(
        "const socket = new WebSocket('wss://example.test/');
         const order = [], step = name => () => order.push(name);
         log([socket.onopen, socket.onmessage, socket.onerror, socket.onclose]);
         socket.addEventListener('message', step('first'));
         socket.onmessage = step('old handler');
         socket.addEventListener('message', step('second'));
         // Keeps the place.
         socket.onmessage = function (event) {
             order.push(['handler', this === socket, event.type, arguments.length]);
         };
         // Loses it.
         socket.onclose = step('never');
         socket.addEventListener('close', step('close listener'));
         socket.onclose = null;
         socket.onclose = step('close handler');
         const object = { handleEvent() { order.push('never'); } };
         socket.onopen = object;
         log([socket.onopen === object, (socket.onerror = 7, socket.onerror)]);
         socket.addEventListener('close', () => log(order));",
    );
    assert_eq!(
        lines(&mut running),
        [json!([null, null, null, null]), json!([true, null])]
    );
    let mut events = host.only().events;
    events.open(None);
    send(&mut events, "x");
    events.closed(closed(1000, ""));
    assert_eq!(
        lines(&mut running),
        [json!([
            "first",
            ["handler", true, "message", 1],
            "second",
            "close listener",
            "close handler"
        ])]
    );
    running.stop();
}

/// Whether the session then goes on is the embedder's to decide, as after any uncaught
/// exception.
#[test]
fn a_handler_that_throws_is_reported_and_the_socket_goes_on() {
    let (running, host) = start(
        "const socket = watch(new WebSocket('wss://example.test/'));
         socket.onmessage = ({ data }) => { throw new Error('handler failed: ' + data); };",
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    send(&mut events, "one");
    send(&mut events, "two");
    let outputs = running.quiet();
    assert_eq!(
        console_text(&outputs),
        [
            r#"["ws","open",1,""]"#,
            r#"["ws","message",1,"one"]"#,
            r#"["ws","message",1,"two"]"#
        ]
    );
    let messages: Vec<&str> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Exception { message, .. } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(messages, ["handler failed: one", "handler failed: two"]);
    assert_eq!(told.closes(), []);
    running.stop();
}

#[test]
fn the_event_constructors_convert_as_web_idl_says() -> TestResult {
    let logged = logged(
        r"
        const data = {}, message = new MessageEvent('m', { data, origin: 'a\ud800', lastEventId: 7, bubbles: 1 });
        log([message.type, message.data === data, message.origin === 'a�', message.lastEventId,
            message.bubbles, message.isTrusted, message instanceof Event]);
        const plain = new MessageEvent('m');
        log([plain.data, plain.origin, plain.lastEventId, plain.source, plain.ports]);
        log([new MessageEvent('m', { data: null, source: null, ports: [] }).data,
            new MessageEvent('m', { data: 0 }).data]);
        const close = new CloseEvent('c', { code: 65536 + 1000.9, reason: 7, wasClean: 'yes' });
        log([close.code, close.reason, close.wasClean, new CloseEvent('c', { code: -1 }).code]);
        const bare = new CloseEvent('c', null);
        log([bare.code, bare.reason, bare.wasClean, bare.cancelable]);
        for (const call of [() => new MessageEvent(), () => new CloseEvent(), () => new MessageEvent('m', 1),
                () => new CloseEvent('c', 'x'), () => new MessageEvent('m', { ports: [{}] }),
                () => new MessageEvent('m', { ports: 1 }), () => new MessageEvent('m', { source: {} }),
                () => new CloseEvent('c', { code: 1n }), () => MessageEvent.prototype.source,
                () => WebSocket.prototype.extensions])
            log(thrown(call));
        ",
    )?;
    assert_eq!(
        logged[..5],
        [
            json!(["m", true, true, "7", true, false, true]),
            json!([null, "", "", null, []]),
            json!([null, 0]),
            json!([1000, "7", true, 65535]),
            json!([0, "", false, false]),
        ]
    );
    let errors = [
        "MessageEvent requires 1 argument, but only 0 present",
        "CloseEvent requires 1 argument, but only 0 present",
        "options must be an object",
        "options must be an object",
        "There is no MessagePort to put in ports",
        "ports must be an iterable object",
        "source must be null",
    ];
    for (line, error) in logged[5..].iter().zip(errors) {
        assert_eq!(*line, json!(format!("TypeError: {error}")));
    }
    for line in &logged[12..] {
        assert!(line.as_str().unwrap().starts_with("TypeError: "), "{line}");
    }
    assert_eq!(logged.len(), 15);
    Ok(())
}

/// The `eventsource` package makes its events with the global class and dispatches them on its
/// own target, through `on…` members of its own.
#[test]
fn a_library_can_make_and_dispatch_its_own_message_events() -> TestResult {
    let logged = logged(
        r"
        class Source extends EventTarget {
            onmessage = null;
            receive(type, data, lastEventId) {
                const event = new MessageEvent(type || 'message',
                    { data, origin: new URL('https://a.test/stream').origin, lastEventId });
                this.onmessage?.(event);
                this.dispatchEvent(event);
            }
        }
        const source = new Source();
        source.onmessage = (event) => log(['handler', event.data]);
        source.addEventListener('token', (event) => log([event.type, event.data, event.origin,
            event.lastEventId, event.target === source, event instanceof MessageEvent]));
        source.receive('token', 'hi', '42');
        ",
    )?;
    assert_eq!(
        logged,
        [
            json!(["handler", "hi"]),
            json!(["token", "hi", "https://a.test", "42", true, true]),
        ]
    );
    Ok(())
}

#[test]
fn structured_clone_refuses_a_socket_and_its_events() {
    let logged = logs(
        "for (const value of [new WebSocket('wss://example.test/'), new MessageEvent('m'), new CloseEvent('c')])
             log(thrown(() => structuredClone({ value })).split(':')[0]);",
    );
    assert_eq!(logged, vec![json!("DataCloneError"); 3]);
}

/// The file loads after all of this is in place, so it can have nothing but what load.js kept.
#[test]
fn a_socket_works_after_the_bundle_has_patched_everything() {
    let (mut running, host) = start(
        r"
        const define = Reflect.defineProperty, ownKeys = Reflect.ownKeys, stringify = JSON.stringify;
        const print = console.log, call = Reflect.apply, names = ['a', 'b'], iterate = Symbol.iterator;
        const bytes = new Uint8Array([1, 2]), view = new DataView(bytes.buffer, 1), blob = new Blob(['b']);
        const sizeOf = Object.getOwnPropertyDescriptor(Blob.prototype, 'size').get;
        const poison = () => { throw new Error('poisoned'); };
        const typed = Object.getPrototypeOf(Uint8Array.prototype);
        const owners = [Function.prototype, Array.prototype, String.prototype, Promise.prototype, typed,
            DataView.prototype, ArrayBuffer.prototype, ArrayBuffer, SharedArrayBuffer.prototype, Object, Reflect, Math,
            Event.prototype, EventTarget.prototype, URL, URL.prototype, Headers.prototype, Blob.prototype,
            DOMException.prototype];
        const names_to_set = ['setTimeout', 'queueMicrotask', 'Event', 'EventTarget', 'URL', 'Headers',
            'Uint8Array', 'DOMException', 'TypeError', 'Blob', 'Object', 'Reflect'];
        // Read by a dictionary or a descriptor that has a prototype.
        const members = ['get', 'set', 'bubbles', 'data', 'origin', 'code', 'reason', 'ports', 'headers', 'protocols'];
        for (let row = 0; row < owners.length; row++) {
            const keys = ownKeys(owners[row]);
            for (let index = 0; index < keys.length; index++) {
                if (keys[index] === 'constructor' || keys[index] === 'prototype' || keys[index] === 'length') continue;
                define(owners[row], keys[index], { __proto__: null, get: () => poison, set: poison, configurable: true });
            }
        }
        for (let index = 0; index < members.length; index++)
            define({}.__proto__, members[index], { __proto__: null, get: poison, set: poison, configurable: true });
        for (let index = 0; index < 4; index++)
            define([].__proto__, index, { __proto__: null, get: poison, set: poison, configurable: true });
        for (let index = 0; index < names_to_set.length; index++) globalThis[names_to_set[index]] = poison;
        const own = { __proto__: null, protocols: { __proto__: null,
            [iterate]: () => { let at = 0; return { __proto__: null, next: () => ({ __proto__: null, done: at === 2, value: at === 2 ? '' : names[at++] }) }; } },
            headers: { __proto__: null, 'X-One': '1' } };
        const socket = new WebSocket('https://example.test/p', own);
        socket.onopen = () => {
            socket.send('text'); socket.send(bytes); socket.send(view); socket.send(blob);
            print(socket.readyState, socket.protocol, socket.bufferedAmount);
        };
        socket.onmessage = (event) => {
            print(event.origin, typeof event.data === 'string' ? event.data : call(sizeOf, event.data, []));
            socket.binaryType = 'arraybuffer';
            if (event.data === 'last') socket.close(3000, 'bye');
        };
        socket.onerror = (event) => print(event.code, event.message);
        socket.onclose = (event) => {
            print(event.code, event.reason, event.wasClean);
            const refused = new WebSocket('wss://example.test/');
            refused.onerror = (event) => print(event.code, refused.readyState);
            print('refused later', refused.readyState);
        };
        print(socket.url);
        ",
    );
    assert_eq!(running.settled(), ["wss://example.test/p"]);
    let Opened {
        request,
        mut events,
        told,
    } = host.only();
    assert_eq!(request.protocols().iter().collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(request.headers().iter().count(), 1);
    events.open(Some("b".into()));
    events.message(binary(2), Box::new(()));
    send(&mut events, "last");
    assert_eq!(
        running.settled(),
        ["1 b 8", "wss://example.test 2", "wss://example.test last",]
    );
    assert_eq!(
        told.sent(),
        [
            MessageData::Text("text".into()),
            MessageData::Binary(vec![1, 2]),
            MessageData::Binary(vec![2]),
            MessageData::Binary(b"b".to_vec()),
        ]
    );
    assert_eq!(told.closes(), [Some((3000, "bye".into()))]);
    host.refuses.store(true, Ordering::SeqCst);
    events.closed(SocketEnd::Failed(HttpError::Timeout));
    assert_eq!(
        running.settled(),
        [
            "timeout WebSocket failed: the server did not answer in time",
            "1006  false",
            "refused later 0",
            "busy 3"
        ]
    );
    running.stop();
}

/// The session holds a socket that the bundle let go of until its end, and no longer.
#[test]
fn a_forgotten_socket_still_gets_its_events() {
    let (mut running, host) = start(
        "let weak;
         (() => {
             const socket = new WebSocket('wss://example.test/');
             socket.onmessage = event => log(event.data);
             weak = new WeakRef(socket);
         })();
         // Its messages ask whether the other one is still there.
         new WebSocket('wss://example.test/').onmessage = () => log(weak.deref() !== undefined);",
    );
    let mut opened = host.opened();
    let mut other = opened.remove(1).events;
    let mut events = opened.remove(0).events;
    events.open(None);
    other.open(None);
    // Each of these collects the garbage first.
    assert_eq!(lines(&mut running), [] as [Json; 0]);
    send(&mut events, "still here");
    assert_eq!(lines(&mut running), [json!("still here")]);
    events.closed(closed(1000, ""));
    assert_eq!(lines(&mut running), [] as [Json; 0]);
    send(&mut other, "?");
    assert_eq!(lines(&mut running), [json!(false)]);
    running.stop();
}
