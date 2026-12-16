//! The socket functions in a running session, against a client the test plays by hand: what
//! they refuse, what `deliver` is called with, what comes after a close, when a lease goes
//! back, how a session's sockets end with it, and their turn among everything else. They are
//! reached through the test-only `__dektoSocketTest`. The lane alone is in `socket/tests.rs`.
use std::sync::atomic::AtomicUsize;

use rquickjs::{Context, Function, Persistent, Runtime};

use super::headroom::with_headroom;
use super::http::ACK;
use super::*;
use crate::http::tests::Lease;
use crate::session::{Session, http_calls, socket_calls};
use crate::socket::tests::{ByHand, Opened, binary, closed, text};
use crate::{
    HttpBusy, HttpHost, HttpReply, HttpTicket, NativeHttp, NativeSockets, SocketBusy, SocketEvents,
    SocketHandle, SocketHost,
};
use dekto_core::http::{HttpError, HttpRequest, MAX_REQUEST_HEADERS, MAX_URL_BYTES};
use dekto_core::socket::{
    MAX_CLOSE_REASON_BYTES, MAX_MESSAGE_BYTES, MAX_PROTOCOL_BYTES, MAX_PROTOCOLS, MAX_SOCKETS,
    MAX_UNTAKEN_MESSAGES, MessageData, SocketClose, SocketEnd, SocketMessage, SocketRequest,
    failure_text,
};

/// The functions; `say(name)`, a `deliver` that logs; `connect(name)`, which opens a socket
/// with it; and `attempt(call)`, which logs what a call returned, or the code or else the name
/// of what it threw.
const PRIMITIVE: &str = "
    const {open, send, close, buffered} = __dektoSocketTest;
    const url = 'wss://example.test/';
    const show = value => value instanceof ArrayBuffer
        ? `bytes ${new Uint8Array(value).join()}` : JSON.stringify(value);
    const say = name => (kind, value) => console.log(name, kind, show(value));
    const connect = name => open(url, [], [], say(name));
    const attempt = call => {
        try { console.log(call()); } catch (error) { console.log('threw', error.code ?? error.name); }
    };
";

/// `source` after the functions, with sockets opened by `host`.
fn exposed(source: &str, host: Option<Arc<dyn SocketHost>>) -> Options {
    Options {
        sockets: NativeSockets::exposed(host),
        ..options(&format!("{PRIMITIVE}{source}"))
    }
}

/// A session that ran `source`, and its client.
fn start(source: &str) -> (Running, Arc<ByHand>) {
    let host = Arc::new(ByHand::default());
    (Running::start(exposed(source, Some(host.clone()))), host)
}

/// `source`, which also runs the next of `steps`, JS functions, at each press.
fn stepping(source: &str, steps: &str) -> String {
    format!(
        "{ACK} {source}
         const steps = [{steps}];
         __dekto.listen({{event() {{ steps.shift()(); }}, fatal() {{}}}});"
    )
}

/// [`start`] with the JS thread held each time `source` logs `hold`, until the test sends on
/// the returned sender, so that the test decides what waits when JS goes on.
fn holding(source: &str) -> (Running, Arc<ByHand>, mpsc::Sender<()>) {
    let host = Arc::new(ByHand::default());
    let (running, release) = Running::holding(exposed(source, Some(host.clone())), is_hold);
    (running, host, release)
}

fn is_hold(output: &Output) -> bool {
    matches!(output, Output::Console { text, .. } if text == "hold")
}

/// A counter of leases that came back.
#[derive(Clone, Default)]
struct Leases(Arc<AtomicUsize>);

impl Leases {
    fn lease(&self) -> Box<dyn Send> {
        Box::new(Lease(self.0.clone()))
    }

    fn returned(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

/// The console lines until `running` stops, and why it did.
fn stopped(running: Running) -> (Vec<String>, StopReason) {
    let mut lines = running.evaluated;
    let reason = loop {
        match running.outputs.recv_timeout(DEADLINE).unwrap() {
            Output::Console { text, .. } => lines.push(text),
            Output::Stopped(reason) => break reason,
            _ => {}
        }
    };
    running.handle.join().unwrap();
    (lines, reason)
}

const GOING_AWAY: &[Option<(u16, String)>] = &[Some((1001, String::new()))];

#[test]
fn the_functions_are_neither_on_dekto_nor_global_unless_a_test_exposes_them() {
    let source = "console.log(typeof __dektoSocketTest,
        Reflect.ownKeys(__dekto).filter(key => /socket/i.test(String(key))).length);";
    let mut running = Running::start(Options {
        sockets: NativeSockets::new(Arc::new(ByHand::default())),
        ..options(source)
    });
    assert_eq!(running.settled(), ["undefined 0"]);
    running.stop();
}

#[test]
fn what_happens_to_a_socket_reaches_deliver_in_order_and_wakes_parked_js() {
    let (mut running, host) = start("console.log(connect('a'), connect('b'));");
    assert_eq!(running.settled(), ["1 2"]);
    let mut opened = host.opened();
    let Opened { mut events, .. } = opened.remove(0);
    events.open(Some("chat".into()));
    events.message(text("h\u{e9} \u{1f600}"), Box::new(()));
    events.message(text(""), Box::new(()));
    events.message(binary(3), Box::new(()));
    events.message(binary(0), Box::new(()));
    events.closed(closed(1000, "bye"));
    // Nothing else wakes it.
    let outputs = running
        .until(|output| matches!(output, Output::Console { text, .. } if text.contains("closed")));
    assert_eq!(
        console_text(&outputs),
        [
            r#"a open "chat""#,
            "a message \"h\u{e9} \u{1f600}\"",
            r#"a message """#,
            "a message bytes 7,7,7",
            "a message bytes ",
            r#"a closed {"code":1000,"reason":"bye","clean":true,"error":null,"message":null,"buffered":0}"#,
        ]
    );
    let Opened {
        mut events, told, ..
    } = opened.remove(0);
    events.open(None);
    assert_eq!(running.settled(), [r#"b open """#]);
    told.buffered.store(7, Ordering::SeqCst);
    events.closed(SocketEnd::Failed(HttpError::Timeout));
    assert_eq!(
        running.settled(),
        [format!(
            r#"b closed {{"code":1006,"reason":"","clean":false,"error":"timeout","message":"{}","buffered":7}}"#,
            failure_text(HttpError::Timeout)
        )]
    );
    assert_eq!(told.closes(), []);
    running.stop();
    // JS heard of both ends, so there was nothing left to end.
    assert_eq!(told.closes(), []);
}

#[test]
fn the_end_is_a_bare_object_and_each_binary_message_a_buffer_of_its_own() {
    let (mut running, host) = start(
        "const buffers = [];
         open(url, [], [], function (kind, value) {
             if (kind === 'message') buffers.push(value);
             if (kind !== 'closed') return;
             console.log(this === undefined || this === globalThis, arguments.length);
             console.log(Object.getPrototypeOf(value), Reflect.ownKeys(value).join());
             console.log(buffers[0] !== buffers[1], buffers[0].byteLength);
         });",
    );
    let Opened { mut events, .. } = host.only();
    events.open(None);
    events.message(binary(2), Box::new(()));
    events.message(binary(2), Box::new(()));
    events.closed(closed(1000, ""));
    assert_eq!(
        running.settled(),
        [
            "true 2",
            "null code,reason,clean,error,message,buffered",
            "true 2"
        ]
    );
    running.stop();
}

#[test]
fn a_request_reaches_the_client_exactly() {
    let (mut running, host) = start(
        "console.log(open('ws://example.test/a?b', ['chat', 'v2'],
             ['X-One', '1', 'Sec-WebSocket-Key', 'x', 'Connection', 'x', 'x-one', '2'], () => {}));",
    );
    assert_eq!(running.settled(), ["1"]);
    let request = host.only().request;
    assert_eq!(request.url().as_str(), "ws://example.test/a?b");
    assert_eq!(
        request.protocols().iter().collect::<Vec<_>>(),
        ["chat", "v2"]
    );
    let headers: Vec<(&str, &[u8])> = request
        .headers()
        .iter()
        .map(|header| (header.name.as_str(), header.value.as_bytes()))
        .collect();
    assert_eq!(headers, [("x-one", &b"1"[..]), ("x-one", &b"2"[..])]);
    running.stop();
}

/// Refused calls use up no token and no place.
#[test]
fn open_refuses_what_makes_no_sense_before_the_client_hears_of_it() {
    let long_url = format!("'wss://example.test/'.padEnd({}, 'a')", MAX_URL_BYTES + 1);
    let long_name = format!("['a'.repeat({})]", MAX_PROTOCOL_BYTES + 1);
    let many_names = format!(
        "Array.from({{length: {}}}, (_, index) => `p${{index}}`)",
        MAX_PROTOCOLS + 1
    );
    let many_headers = format!("Array({}).fill('a')", 2 * (MAX_REQUEST_HEADERS + 1));
    let proxy = "new Proxy([], {get() { console.log('trap'); return 0; }})";
    let deliver = "() => {}";
    let calls = [
        ("url, [], []", "TypeError"),
        ("undefined, [], [], () => {}", "invalid_argument"),
        ("7, [], [], () => {}", "invalid_argument"),
        (
            "{toString: () => url}, [], [], () => {}",
            "invalid_argument",
        ),
        ("'', [], [], () => {}", "invalid_argument"),
        (
            r"'wss://example.test/\ud800', [], [], () => {}",
            "invalid_argument",
        ),
        (&format!("{long_url}, [], [], {deliver}"), "too_large"),
        ("url, undefined, [], () => {}", "invalid_argument"),
        ("url, 'chat', [], () => {}", "invalid_argument"),
        ("url, {length: 0}, [], () => {}", "invalid_argument"),
        ("url, [7], [], () => {}", "invalid_argument"),
        ("url, [,], [], () => {}", "invalid_argument"),
        ("url, [''], [], () => {}", "invalid_argument"),
        ("url, ['a b'], [], () => {}", "invalid_argument"),
        ("url, ['a', 'A'], [], () => {}", "invalid_argument"),
        (r"url, ['\ud800'], [], () => {}", "invalid_argument"),
        (
            &format!("url, {long_name}, [], {deliver}"),
            "invalid_argument",
        ),
        (
            &format!("url, {many_names}, [], {deliver}"),
            "invalid_argument",
        ),
        (&format!("url, {proxy}, [], {deliver}"), "invalid_argument"),
        ("url, [], null, () => {}", "invalid_argument"),
        ("url, [], ['a'], () => {}", "invalid_argument"),
        ("url, [], ['a', 7], () => {}", "invalid_argument"),
        (r"url, [], ['a', 'b\r\nc'], () => {}", "invalid_argument"),
        (&format!("url, [], {many_headers}, {deliver}"), "too_large"),
        (&format!("url, [], {proxy}, {deliver}"), "invalid_argument"),
        ("url, [], [], undefined", "invalid_argument"),
        ("url, [], [], {}", "invalid_argument"),
    ];
    let mut source: Vec<String> = calls
        .iter()
        .map(|(arguments, _)| format!("attempt(() => open({arguments}));"))
        .collect();
    source.push("attempt(() => connect('a'));".into());
    let (mut running, host) = start(&source.join("\n"));
    let lines = running.settled();
    assert_eq!(lines.len(), calls.len() + 1, "{lines:?}");
    for ((arguments, code), line) in calls.iter().zip(&lines) {
        assert_eq!(line, &format!("threw {code}"), "{arguments}");
    }
    assert_eq!(lines.last().unwrap(), "1");
    assert_eq!(host.opened().len(), 1);
    running.stop();
}

#[test]
fn a_getter_that_runs_while_open_decodes_cannot_open_another_one() {
    let (mut running, host) = start(
        "const names = Object.defineProperty(['a'], 0, {get() {
             attempt(() => connect('inner'));
             return 'chat';
         }});
         attempt(() => open(url, names, [], () => {}));
         const throwing = Object.defineProperty(['a'], 0, {get() { throw new Error('boom'); }});
         attempt(() => open(url, throwing, [], () => {}));
         attempt(() => connect('a'));",
    );
    assert_eq!(
        running.settled(),
        ["threw reentrant", "1", "threw invalid_argument", "2"]
    );
    assert_eq!(host.opened().len(), 2);
    running.stop();
}

#[test]
fn a_message_is_copied_as_it_is_when_it_is_sent() {
    let (mut running, host) = start(
        "const token = connect('a');
         const bytes = new Uint8Array([1, 2, 3, 4]);
         attempt(() => send(token, 'h\\u00e9'));
         attempt(() => send(token, 'con' + 'cat'));
         attempt(() => send(token, ''));
         attempt(() => send(token, bytes.buffer));
         attempt(() => send(token, bytes.subarray(1, 3)));
         attempt(() => send(token, new ArrayBuffer(0)));
         bytes.fill(9);",
    );
    assert_eq!(running.settled(), ["3", "6", "0", "4", "2", "0"]);
    assert_eq!(
        host.only().told.sent(),
        [
            MessageData::Text("h\u{e9}".into()),
            MessageData::Text("concat".into()),
            MessageData::Text(String::new()),
            MessageData::Binary(vec![1, 2, 3, 4]),
            MessageData::Binary(vec![2, 3]),
            MessageData::Binary(Vec::new()),
        ]
    );
    running.stop();
}

#[test]
fn send_refuses_what_is_no_message_and_one_over_the_limit() {
    let over = MAX_MESSAGE_BYTES + 1;
    let (mut running, host) = start(&format!(
        r"const token = connect('a');
         for (const data of [undefined, null, 7, {{}}, [1], '\ud800', new DataView(new ArrayBuffer(1)),
                 new Uint16Array(1), {{toString() {{ console.log('called'); return ''; }}}}])
             attempt(() => send(token, data));
         attempt(() => send(token, 'a'.repeat({over})));
         attempt(() => send(token, 'a'.repeat({MAX_MESSAGE_BYTES}) + 'b'));
         attempt(() => send(token, new ArrayBuffer({over})));
         // Two bytes each.
         attempt(() => send(token, 'é'.repeat({})));
         attempt(() => send(token, 'a'.repeat({MAX_MESSAGE_BYTES})));
         attempt(() => send(token, 'still open'));",
        MAX_MESSAGE_BYTES / 2 + 1
    ));
    let mut expected = vec!["threw invalid_argument"; 9];
    expected.extend(["threw too_large"; 4]);
    let whole = MAX_MESSAGE_BYTES.to_string();
    expected.extend([whole.as_str(), "10"]);
    assert_eq!(running.settled(), expected);
    let sent = host.only().told.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].as_bytes().len(), MAX_MESSAGE_BYTES);
    assert_eq!(sent[1], MessageData::Text("still open".into()));
    running.stop();
}

#[test]
fn only_a_token_of_a_socket_the_session_has_names_one() {
    let (mut running, host) = start(
        "connect('a');
         for (const token of [undefined, null, '1', true, {}, [1], 0, -1, 1.5, 2, NaN, Infinity,
                 4294967297, {valueOf() { console.log('called'); return 1; }}])
             console.log(send(token, 'x'), close(token, 1000, ''), buffered(token));
         console.log(send(1, 'x'), buffered(1), close(1, 1000, ''));",
    );
    let mut expected = vec!["1 false null"; 14];
    expected.push("1 0 true");
    assert_eq!(running.settled(), expected);
    let Opened { told, .. } = host.only();
    assert_eq!(told.sent().len(), 1);
    assert_eq!(told.closes(), [Some((1000, String::new()))]);
    running.stop();
}

#[test]
fn close_takes_a_code_an_app_may_send_and_a_reason_that_fits() {
    let fits = "a".repeat(MAX_CLOSE_REASON_BYTES);
    let admitted = [
        ("null, ''", None),
        ("1000, ''", Some((1000, String::new()))),
        ("3000, 'done'", Some((3000, "done".into()))),
        ("4999, '\\u00e9'", Some((4999, "\u{e9}".into()))),
        (&format!("1000, '{fits}'"), Some((1000, fits.clone()))),
    ];
    for (arguments, close) in admitted {
        let (mut running, host) = start(&format!(
            "const token = connect('a'); attempt(() => close(token, {arguments}));"
        ));
        assert_eq!(running.settled(), ["true"], "{arguments}");
        assert_eq!(host.only().told.closes(), [close], "{arguments}");
        running.stop();
    }

    let refused = [
        ("1000", "TypeError"),
        ("null, undefined", "invalid_argument"),
        ("null, 'why'", "invalid_argument"),
        ("undefined, ''", "invalid_argument"),
        ("'1000', ''", "invalid_argument"),
        ("NaN, ''", "invalid_argument"),
        ("1000.5, ''", "invalid_argument"),
        ("-1, ''", "invalid_argument"),
        ("0, ''", "invalid_argument"),
        ("999, ''", "invalid_argument"),
        ("1001, ''", "invalid_argument"),
        ("1005, ''", "invalid_argument"),
        ("2999, ''", "invalid_argument"),
        ("5000, ''", "invalid_argument"),
        // 1000 once it has lost its upper bits.
        ("66536, ''", "invalid_argument"),
        ("1000, 7", "invalid_argument"),
        ("1000, '\\ud800'", "invalid_argument"),
        (&format!("1000, '{fits}b'"), "too_large"),
        (
            &format!("1000, '\\u00e9'.repeat({})", MAX_CLOSE_REASON_BYTES / 2 + 1),
            "too_large",
        ),
    ];
    let calls: Vec<String> = refused
        .iter()
        // Also for a token that names nothing: the arguments come first.
        .map(|(arguments, _)| {
            format!(
                "attempt(() => close(token, {arguments}));
                 attempt(() => close(99, {arguments}));"
            )
        })
        .collect();
    let (mut running, host) = start(&format!("const token = connect('a'); {}", calls.concat()));
    let lines = running.settled();
    assert_eq!(lines.len(), 2 * refused.len());
    for ((arguments, code), pair) in refused.iter().zip(lines.chunks(2)) {
        assert_eq!(
            pair,
            [format!("threw {code}"), format!("threw {code}")],
            "{arguments}"
        );
    }
    let Opened {
        mut events, told, ..
    } = host.only();
    assert_eq!(told.closes(), []);
    // A refused close closes nothing in JS either.
    events.open(None);
    assert_eq!(running.settled(), [r#"a open """#]);
    running.stop();
}

#[test]
fn a_session_has_max_sockets_sockets_until_js_hears_that_one_is_over() {
    let (mut running, host) = start(&stepping(
        &format!(
            "for (let i = 1; i < {MAX_SOCKETS}; i++) connect(i);
             // Its place is free once it hears of its end.
             const last = open(url, [], [], kind => {{
                 if (kind === 'closed') {{ attempt(() => connect('b')); attempt(() => connect('c')); }}
             }});
             attempt(() => connect('over'));"
        ),
        "() => { close(last, null, ''); attempt(() => connect('closing')); }",
    ));
    assert_eq!(running.settled(), ["threw busy"]);
    running.press();
    assert_eq!(running.settled(), ["threw busy"]);
    let mut opened = host.opened();
    assert_eq!(opened.len(), MAX_SOCKETS);
    let last = opened.pop().unwrap();
    last.events.closed(SocketEnd::Closed(None));
    // Refused ones used up no token.
    assert_eq!(
        running.settled(),
        [(MAX_SOCKETS + 1).to_string(), "threw busy".into()]
    );
    running.stop();
}

#[test]
fn without_a_client_or_with_one_that_is_busy_nothing_opens() {
    let mut running = Running::start(exposed(
        "attempt(() => connect('a')); attempt(() => open(7, 7, 7, 7));",
        None,
    ));
    // The arguments are judged first, so the constructor can throw for them.
    assert_eq!(
        running.settled(),
        ["threw unavailable", "threw invalid_argument"]
    );
    running.stop();

    let host = Arc::new(ByHand::default());
    host.refuses.store(true, Ordering::SeqCst);
    let mut running = Running::start(exposed(
        &format!(
            "{ACK} for (let i = 0; i < {MAX_SOCKETS} + 1; i++) attempt(() => connect('a'));
             __dekto.listen({{event() {{ attempt(() => connect('b')); }}, fatal() {{}}}});"
        ),
        Some(host.clone()),
    ));
    // It told each that it opened, and none of it is heard.
    assert_eq!(running.settled(), vec!["threw busy"; MAX_SOCKETS + 1]);
    host.refuses.store(false, Ordering::SeqCst);
    running.press();
    assert_eq!(running.settled(), [(MAX_SOCKETS + 2).to_string()]);
    let mut opened = host.only();
    opened.events.open(None);
    assert_eq!(running.settled(), [r#"b open """#]);
    running.stop();
}

/// A client that says everything before `open` returns.
struct Immediate;

impl SocketHost for Immediate {
    fn open(
        &self,
        _: SocketRequest,
        mut events: SocketEvents,
    ) -> Result<Arc<dyn SocketHandle>, SocketBusy> {
        events.open(None);
        events.message(text("a"), Box::new(()));
        events.closed(closed(1000, ""));
        Ok(Arc::new(crate::socket::tests::Told::default()))
    }
}

#[test]
fn what_comes_while_open_runs_waits_for_later_turns() {
    let mut running = Running::start(exposed(
        "const token = open(url, [], [], kind => console.log(token, kind));
         console.log('returned', token);",
        Some(Arc::new(Immediate)),
    ));
    assert_eq!(
        running.settled(),
        ["returned 1", "1 open", "1 message", "1 closed"]
    );
    running.stop();
}

#[test]
fn after_close_only_the_end_comes_whatever_waits_or_is_on_its_way() {
    let (mut running, host, release) = holding(&stepping(
        "const token = connect('a');",
        "() => { console.log('hold'); console.log(close(token, 1000, 'done')); },
         () => console.log(send(token, 'late'), buffered(token), close(token, 4000, '')),
         () => console.log(send(token, 'x'), buffered(token), close(token, null, ''))",
    ));
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    assert_eq!(running.settled(), [r#"a open """#]);
    running.press();
    running.until(is_hold);
    // Two wait when JS closes, and the client says one more before it hears of it.
    let leases = Leases::default();
    events.message(text("waits"), leases.lease());
    events.message(binary(3), leases.lease());
    let (sender, receiver) = mpsc::channel();
    let late = leases.clone();
    *told.on_close.lock().unwrap() = Some(Box::new(move || {
        // Those that wait keep their leases until the client knows why.
        let before = late.returned();
        events.message(text("on its way"), late.lease());
        sender.send((events, before, late.returned())).unwrap();
    }));
    release.send(()).unwrap();
    let (events, before, after) = receiver.recv_timeout(DEADLINE).unwrap();
    assert_eq!((before, after), (0, 1));
    assert_eq!(running.settled(), ["true"]);
    assert_eq!(leases.returned(), 3);
    // Until its end it is a socket like another, whose client takes nothing more.
    told.buffered.store(4, Ordering::SeqCst);
    running.press();
    assert_eq!(running.settled(), ["4 4 true"]);
    events.closed(closed(1000, "done"));
    assert_eq!(
        running.settled(),
        [
            r#"a closed {"code":1000,"reason":"done","clean":true,"error":null,"message":null,"buffered":4}"#
        ]
    );
    running.press();
    assert_eq!(running.settled(), ["1 null false"]);
    assert_eq!(
        told.closes(),
        [Some((1000, "done".into())), Some((4000, String::new()))]
    );
    running.stop();
}

#[test]
fn a_socket_closed_while_it_connects_or_at_its_opening_hears_only_its_end() {
    let (mut running, host) = start(
        "close(connect('a'), null, '');
         const token = open(url, [], [], (kind, value) => {
             say('b')(kind, value);
             if (kind === 'open') close(token, null, '');
         });",
    );
    let mut opened = host.opened();
    let leases = Leases::default();
    for Opened {
        events: client,
        told,
        ..
    } in &mut opened
    {
        client.open(None);
        client.message(text("a"), leases.lease());
        assert_eq!(told.buffered.load(Ordering::SeqCst), 0);
    }
    assert_eq!(running.settled(), [r#"b open """#]);
    assert_eq!(leases.returned(), 2);
    for Opened { events, told, .. } in opened {
        assert_eq!(told.closes(), [None]);
        events.closed(SocketEnd::Closed(None));
    }
    let end =
        r#"closed {"code":1005,"reason":"","clean":true,"error":null,"message":null,"buffered":0}"#;
    assert_eq!(running.settled(), [format!("a {end}"), format!("b {end}")]);
    running.stop();
}

/// The client's thread sends as fast as its leases allow, while JS closes at some message of
/// its own choice.
#[test]
fn no_message_passes_a_close_however_the_threads_interleave() {
    let (mut running, host) = start(
        "let heard = 0, ended = false;
         const token = open(url, [], [], kind => {
             if (kind === 'message' && ended) console.log('after close');
             if (kind === 'message' && ++heard === 500) ended = close(token, null, '');
             if (kind === 'closed') console.log('over', heard);
         });",
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    let leases = Leases::default();
    let back = leases.clone();
    // Detects a hang only: without it, a session that takes no message keeps the client here.
    let deadline = std::time::Instant::now() + DEADLINE;
    let client = std::thread::spawn(move || {
        events.open(None);
        let mut sent = 0;
        let mut after_close = 0;
        while after_close < 100 {
            assert!(
                std::time::Instant::now() < deadline,
                "only {} of {sent} leases came back",
                back.returned()
            );
            if sent - back.returned() < MAX_UNTAKEN_MESSAGES {
                events.message(text("x"), back.lease());
                sent += 1;
                if !told.closes().is_empty() || after_close > 0 {
                    after_close += 1;
                }
            }
            std::thread::yield_now();
        }
        events.closed(SocketEnd::Closed(None));
        sent
    });
    let sent = client.join().unwrap();
    assert_eq!(running.settled(), ["over 500"]);
    assert_eq!(leases.returned(), sent);
    running.stop();
}

/// Gives a client's `buffered` a 1 when it is dropped.
struct Marks(Arc<crate::socket::tests::Told>);

impl Drop for Marks {
    fn drop(&mut self) {
        self.0.buffered.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn a_lease_goes_back_before_js_looks_at_its_message() {
    let (mut running, host) =
        start("const token = open(url, [], [], () => console.log(buffered(token)));");
    let Opened {
        mut events, told, ..
    } = host.only();
    events.open(None);
    events.message(text("a"), Box::new(Marks(told.clone())));
    events.message(binary(1), Box::new(Marks(told)));
    assert_eq!(running.settled(), ["0", "1", "2"]);
    running.stop();
}

#[test]
fn a_message_the_heap_cannot_hold_stops_the_session_and_gives_its_lease_back() {
    const HEAP: usize = 8 * 1024 * 1024;
    let long = SocketMessage::new(MessageData::Text("a".repeat(MAX_MESSAGE_BYTES))).unwrap();
    for message in [long, binary(MAX_MESSAGE_BYTES)] {
        let host = Arc::new(ByHand::default());
        let mut options = exposed("connect('a');", Some(host.clone()));
        options.limits.memory_bytes = HEAP;
        let running = Running::start(options);
        let Opened {
            mut events, told, ..
        } = host.only();
        let leases = Leases::default();
        events.open(None);
        events.message(message, leases.lease());
        let (lines, reason) = stopped(running);
        assert_eq!(lines, [r#"a open """#]);
        assert_eq!(reason, StopReason::OutOfMemory { limit_bytes: HEAP });
        assert_eq!(leases.returned(), 1);
        assert_eq!(told.closes(), GOING_AWAY);
    }
}

/// 4 Mi wide units are within the limit, so they are converted, and their 12 MiB copy is the
/// call's first large request. They are built before the heap is measured, so the session
/// always reaches the call: a bundle that fills a heap of fixed size can run out of it first.
#[test]
fn a_string_the_heap_cannot_convert_stops_the_session_and_sends_nothing() -> TestResult {
    /// Room for small allocations and the engine's errors, none for the copy.
    const HEADROOM: usize = 4 * 1024 * 1024;
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    let limit_bytes = Limits::default().memory_bytes;
    let reserve = Rc::new(Reserve::arm(&context, limit_bytes)?);
    let _guard = ReserveGuard(&reserve);
    let state = Rc::new(Session::new(
        limit_bytes,
        Arc::default(),
        reserve.clone(),
        Arc::default(),
    ));
    let host = Arc::new(ByHand::default());
    let (keys, out_of_memory) = with_headroom(
        &runtime,
        &context,
        |ctx| {
            let keys = http_calls::functions(ctx, &state, &NativeHttp::default())?.keys;
            let sockets = NativeSockets::new(host.clone());
            let functions = socket_calls::functions(ctx, &state, &sockets, &keys)?;
            let setup: Function = ctx.eval(
                r"(open, send) => {
                    const token = open('wss://example.test/', [], [], () => {});
                    const wide = 'ࠀ'.repeat(4 * 1024 * 1024);
                    return () => send(token, wide);
                }",
            )?;
            let attempt: Function = setup.call((functions.open, functions.send))?;
            Ok((keys, Persistent::save(ctx, attempt)))
        },
        HEADROOM,
        |ctx, (keys, attempt)| {
            let sent = attempt
                .restore(ctx)
                .and_then(|attempt| attempt.call::<_, bool>(()));
            assert!(sent.is_err());
            (keys, crate::diagnostics::out_of_memory(ctx, &ctx.catch()))
        },
    )?;
    // The engine's failure is not a refusal.
    assert!(out_of_memory);
    assert_eq!(state.reason(), StopReason::OutOfMemory { limit_bytes });
    let told = host.only().told;
    assert_eq!(told.sent(), []);
    // What the session holds goes before the engine.
    state.clear_services();
    drop(keys);
    assert_eq!(told.closes(), GOING_AWAY);
    Ok(())
}

/// An ordinary exception of a getter becomes `invalid_argument`; this one must not.
#[test]
fn a_getter_that_fills_the_heap_while_open_decodes_stops_the_session() {
    const HEAP: usize = 8 * 1024 * 1024;
    let host = Arc::new(ByHand::default());
    let mut options = exposed(
        "const names = Object.defineProperty(['a'], 0, {get() {
             for (const hog = [];;) hog.push(new ArrayBuffer(65536));
         }});
         attempt(() => open(url, names, [], () => {}));
         console.log('after');",
        Some(host.clone()),
    );
    options.limits.memory_bytes = HEAP;
    let (lines, reason) = stopped(Running::start(options));
    assert_eq!(lines, Vec::<String>::new());
    assert_eq!(reason, StopReason::OutOfMemory { limit_bytes: HEAP });
    assert_eq!(host.opened().len(), 0);
}

#[test]
fn a_session_that_ends_closes_its_sockets_and_gives_every_lease_back() {
    let (mut running, host, release) = holding(&stepping(
        "connect('a'); connect('b');",
        "() => console.log('hold')",
    ));
    let mut opened = host.opened();
    opened[0].events.open(None);
    assert_eq!(running.settled(), [r#"a open """#]);
    running.press();
    running.until(is_hold);
    let leases = Leases::default();
    opened[0].events.message(text("waits"), leases.lease());
    running.handle.shutdown();
    // The session is over, though its thread has not seen it yet.
    assert_eq!(leases.returned(), 1);
    opened[0].events.message(text("late"), leases.lease());
    assert_eq!(leases.returned(), 2);
    release.send(()).unwrap();
    assert_eq!(stopped(running), (Vec::new(), StopReason::Shutdown));
    for Opened {
        mut events, told, ..
    } in opened
    {
        assert_eq!(told.closes(), GOING_AWAY);
        events.message(text("later"), leases.lease());
        events.closed(SocketEnd::Closed(None));
    }
    assert_eq!(leases.returned(), 4);
}

/// A reload starts a session while the clients of the one before still run down. Both count
/// their tokens from 1.
#[test]
fn nothing_of_an_older_session_reaches_the_next_one() {
    let (older, old_host) = start("connect('old');");
    let mut old = old_host.only();
    old.events.open(None);
    older.quiet();
    older.stop();
    let (mut running, host) = start("connect('new');");
    let mut new = host.only();
    new.events.open(None);
    let leases = Leases::default();
    old.events.message(text("late"), leases.lease());
    assert_eq!(leases.returned(), 1);
    old.events.closed(closed(1000, ""));
    assert_eq!(running.settled(), [r#"new open """#]);
    new.events.message(text("a"), Box::new(()));
    assert_eq!(running.settled(), [r#"new message "a""#]);
    assert_eq!(new.told.closes(), []);
    running.stop();
}

#[test]
fn a_stopped_session_has_no_sockets_and_opens_none() {
    let host = Arc::new(ByHand::default());
    let (running, release) = Running::holding(
        exposed(
            &format!(
                "{ACK} const token = connect('a');
                 __dekto.listen({{event() {{}}, fatal() {{
                     attempt(() => connect('b'));
                     attempt(() => send(token, 'x'));
                     attempt(() => close(token, null, ''));
                     attempt(() => buffered(token));
                 }}}});
                 try {{ __dekto.commit({{version: 0, ops: 7}}); }} catch (_) {{}}"
            ),
            Some(host.clone()),
        ),
        |output| matches!(output, Output::Ready),
    );
    let Opened {
        mut events, told, ..
    } = host.only();
    // Held as it reports ready, before the run ends: the stop itself closed it.
    assert_eq!(told.closes(), GOING_AWAY);
    let leases = Leases::default();
    events.open(None);
    events.message(text("late"), leases.lease());
    assert_eq!(leases.returned(), 1);
    drop(release);
    let (lines, _) = stopped(running);
    assert_eq!(lines, ["threw stopped", "1", "false", "null"]);
    assert_eq!(told.sent(), []);
    assert_eq!(told.closes(), []);
}

/// Losing the events does not say that the connection is gone too.
#[test]
fn a_client_that_breaks_the_order_or_loses_the_events_ends_the_socket_and_is_told() {
    let crashed = format!(
        r#"closed {{"code":1006,"reason":"","clean":false,"error":"crashed","message":"{}","buffered":0}}"#,
        failure_text(HttpError::Crashed)
    );
    let (mut running, host) = start("connect('a'); connect('b');");
    let mut opened = host.opened();
    let lost = opened.pop().unwrap();
    let mut early = opened.pop().unwrap();
    let leases = Leases::default();
    early.events.message(text("early"), leases.lease());
    assert_eq!(leases.returned(), 1);
    drop(lost.events);
    assert_eq!(
        running.settled(),
        [format!("a {crashed}"), format!("b {crashed}")]
    );
    for told in [early.told, lost.told] {
        assert_eq!(told.closes(), GOING_AWAY);
    }
    running.stop();
}

#[test]
fn a_deliver_that_throws_is_reported_and_the_socket_goes_on() {
    let (running, host) = start(
        "open(url, [], [], (kind, value) => {
             console.log(kind);
             if (kind === 'open') throw new Error('boom');
         });",
    );
    let mut events = host.only().events;
    let leases = Leases::default();
    events.open(None);
    events.message(text("a"), leases.lease());
    let outputs = running.quiet();
    assert_eq!(console_text(&outputs), ["open", "message"]);
    let uncaught = outputs
        .iter()
        .filter(|output| format!("{output:?}").contains("boom"));
    assert_eq!(uncaught.count(), 1, "{outputs:?}");
    assert_eq!(leases.returned(), 1);
    running.stop();
}

/// A client whose sockets open at once, and that has the next message each time JS sends.
#[derive(Default)]
struct Flowing;

struct Flow(Mutex<SocketEvents>);

impl SocketHost for Flowing {
    fn open(
        &self,
        _: SocketRequest,
        mut events: SocketEvents,
    ) -> Result<Arc<dyn SocketHandle>, SocketBusy> {
        events.open(None);
        Ok(Arc::new(Flow(Mutex::new(events))))
    }
}

impl SocketHandle for Flow {
    fn send(&self, message: SocketMessage) {
        self.0.lock().unwrap().message(message, Box::new(()));
    }

    fn close(&self, _: Option<SocketClose>) {}

    fn buffered(&self) -> usize {
        0
    }
}

/// `flow(name)` opens a socket that has a next message waiting whenever JS takes one, until
/// `done()`, or long after anything else should have had its turn.
const FLOW: &str = "
    let flowed = 0;
    const flow = (name, done) => {
        const token = open(url, [], [], kind => {
            if (kind === 'message') console.log(name);
            if (!done() && ++flowed < 200) send(token, '');
        });
    };
";

/// Neither waits for the other to run dry: the socket never does, and the events are all there
/// before its first message.
#[test]
fn a_socket_that_always_has_a_message_and_a_queue_of_events_take_turns() {
    const EVENTS: usize = 5;
    let host: Arc<dyn SocketHost> = Arc::new(Flowing);
    let (mut running, release) = Running::holding(
        exposed(
            &format!(
                "{ACK} {FLOW}
                 let presses = 0;
                 __dekto.listen({{event() {{ presses++; console.log('press'); }}, fatal() {{}}}});
                 flow('message', () => presses === {EVENTS});"
            ),
            Some(host),
        ),
        |output| matches!(output, Output::Ready),
    );
    for _ in 0..EVENTS {
        running.press();
    }
    release.send(()).unwrap();
    // The first turn is the opening's.
    let mut expected = vec!["press"];
    for _ in 1..EVENTS {
        expected.extend(["message", "press"]);
    }
    expected.push("message");
    assert_eq!(running.settled(), expected);
    running.stop();
}

/// Answers every request with an empty 200 at once.
struct Answering;

struct Answered;

impl HttpTicket for Answered {
    fn cancel(&self) {}

    fn read(&self, _: dekto_core::http::BodyDemand) {}
}

impl HttpHost for Answering {
    fn submit(&self, _: HttpRequest, reply: HttpReply) -> Result<Box<dyn HttpTicket>, HttpBusy> {
        let response = crate::http::tests::response(200, b"");
        reply.complete(Ok(response), Box::new(()));
        Ok(Box::new(Answered))
    }
}

#[test]
fn two_sockets_fetch_and_timers_all_get_their_turns() {
    const ROUNDS: usize = 5;
    let mut running = Running::start(Options {
        http: NativeHttp::new(Arc::new(Answering)),
        ..exposed(
            &format!(
                "{FLOW}
                 let timers = 0, fetches = 0;
                 const done = () => timers === {ROUNDS} && fetches === {ROUNDS};
                 const tick = () => {{
                     console.log('timer');
                     if (++timers < {ROUNDS}) setTimeout(tick, 0);
                 }};
                 const get = () => fetch('https://example.test/').then(() => {{
                     console.log('fetch');
                     if (++fetches < {ROUNDS}) return get();
                 }});
                 flow('a', done); flow('b', done);
                 setTimeout(tick, 0); get();"
            ),
            Some(Arc::new(Flowing)),
        )
    });
    let lines = running.settled();
    for (name, rounds) in [("timer", ROUNDS), ("fetch", ROUNDS)] {
        let count = lines.iter().filter(|line| *line == name).count();
        assert_eq!(count, rounds, "{lines:?}");
    }
    let messages: Vec<&str> = lines
        .iter()
        .map(String::as_str)
        .filter(|line| ["a", "b"].contains(line))
        .collect();
    // The flow ended because the others were done, not because it gave up.
    assert!((4..100).contains(&messages.len()), "{lines:?}");
    for pair in messages.windows(2) {
        assert_ne!(pair[0], pair[1], "{lines:?}");
    }
    running.stop();
}
